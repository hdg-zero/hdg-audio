//! Lien avec PipeWire et WirePlumber, par le protocole natif.
//!
//! Les rappels de la bibliothèque ne font que mettre des événements en file ; [`Mixer::turn`] les
//! applique ensuite. L'état a donc un seul propriétaire, et une coupure peut survenir n'importe quand.
//!
//! hdg-audio ne mémorise rien. Un volume, un port ou un profil est demandé avec `save`, une sortie par
//! défaut ou un déplacement passe par les métadonnées : WirePlumber retient le tout.

mod meter;
mod pod;
mod world;

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::{Context as _, bail};
use pipewire::{
    context::ContextRc,
    core::CoreRc,
    device::{Device, DeviceListener},
    loop_::Timeout,
    main_loop::MainLoopRc,
    metadata::{Metadata, MetadataListener},
    node::{Node, NodeListener, NodeState},
    properties::{PropertiesBox, properties},
    registry::{GlobalObject, RegistryRc},
    spa::{
        param::{ParamInfo, ParamInfoFlags, ParamType},
        pod::{Pod, Value, deserialize::PodDeserializer},
        utils::dict::DictRef,
    },
    types::ObjectType,
};

pub use meter::EVERY as METER_EVERY;

use crate::{
    label::Props,
    model::Snapshot,
    volume::{self, Ramp},
};
use meter::Meter;
use pod::Change;
use world::{Control, Role, World};

/// Attente entre deux tentatives de connexion.
const RETRY: Duration = Duration::from_secs(1);

/// Durée laissée à l'écho d'un volume avant de se fier de nouveau à l'état observé.
const ECHO: Duration = Duration::from_millis(500);

/// Attente de l'écho d'un pas avant d'envoyer le suivant quand même : un pilote qui arrondit ne signale
/// pas toujours un petit changement.
const PATIENCE: Duration = Duration::from_millis(60);

/// Une réponse vide est redemandée : pendant qu'une carte change, PipeWire en donne parfois une, alors que
/// la route est toujours là. Au bout de quelques-unes, il n'y a vraiment plus rien.
const EMPTY: u32 = 3;

const EPIPE: i32 = -32;

/// Changement de volume demandé.
#[derive(Clone, Debug, PartialEq)]
pub enum Volume {
    /// Volume d'ensemble, en pourcentage. La balance est conservée.
    To(u32),
    /// Écart en points, depuis le dernier volume demandé.
    By(i32),
    /// Balance, de −100 à 100.
    Balance(i32),
    /// Volume de certains canaux, par nom court.
    Channels(Vec<(String, u32)>),
}

enum Event {
    Version(String),
    Done(i32),
    Error { id: u32, code: i32, text: String },
    Global(GlobalObject<PropertiesBox>),
    Gone(u32),
    Info { id: u32, props: Option<Props>, params: Vec<(u32, bool)>, running: bool },
    Param { id: u32, kind: u32, value: Value },
    Metadata { subject: u32, key: Option<String>, value: Option<String> },
}

type Queue = Rc<RefCell<VecDeque<Event>>>;

/// Objet suivi. L'écoute précède l'objet : elle est détruite d'abord.
enum Bound {
    Node(#[allow(dead_code)] NodeListener, Node),
    Device(#[allow(dead_code)] DeviceListener, Device),
    Metadata(#[allow(dead_code)] MetadataListener, Metadata),
}

/// Paramètre en cours de lecture : la liste précédente reste valable jusqu'à la fin.
#[derive(Default)]
struct Pending {
    values: Vec<Value>,
    /// Le paramètre a encore changé entre-temps : il faudra le relire. Une seule lecture à la fois,
    /// pour que deux réponses ne se mélangent pas.
    again: bool,
    /// Réponses vides déjà reçues.
    empty: u32,
}

struct Link {
    // Les objets sont détruits avant la connexion qui les porte.
    meters: HashMap<u64, Meter>,
    bound: HashMap<u32, Bound>,
    metadata: Option<u32>,
    registry: (pipewire::registry::Listener, RegistryRc),
    _listener: pipewire::core::Listener,
    core: CoreRc,
    /// Dernier état annoncé de chaque paramètre : son changement indique une nouvelle valeur.
    serials: HashMap<(u32, u32), bool>,
    pending: HashMap<(u32, u32), Pending>,
    /// Lectures demandées depuis la dernière synchronisation.
    asked: Vec<(u32, u32)>,
    waiting: VecDeque<(i32, Vec<(u32, u32)>)>,
    sync_needed: bool,
}

impl Link {
    /// Demande la valeur d'un paramètre, s'il sert ici.
    fn read(&mut self, id: u32, kind: u32) {
        let param = ParamType::from_raw(kind);
        let useful = match self.bound.get(&id) {
            Some(Bound::Node(..)) => param == ParamType::Props,
            Some(Bound::Device(..)) => {
                [ParamType::EnumProfile, ParamType::Profile, ParamType::EnumRoute, ParamType::Route]
                    .contains(&param)
            }
            _ => false,
        };
        if !useful {
            return;
        }
        if let Some(pending) = self.pending.get_mut(&(id, kind)) {
            pending.again = true;
            return;
        }
        match self.bound.get(&id) {
            Some(Bound::Node(_, node)) => node.enum_params(0, Some(param), 0, u32::MAX),
            Some(Bound::Device(_, device)) => device.enum_params(0, Some(param), 0, u32::MAX),
            _ => {}
        }
        self.pending.insert((id, kind), Pending::default());
        self.asked.push((id, kind));
        self.sync_needed = true;
    }
}

/// Volume en route vers son but.
struct Motion {
    ramp: Ramp,
    control: Control,
    /// Dernier envoi, et prochain au plus tard.
    sent: Instant,
    next: Instant,
    expires: Option<Instant>,
    /// Dernier volume observé. Le pas suivant attend qu'il ait changé : une baisse demandée ailleurs
    /// est ainsi vue avant de continuer à monter.
    seen: Vec<f32>,
    /// Volume venu d'ailleurs. Un dernier pas, parti juste avant, peut encore l'écraser : il est alors
    /// rétabli.
    yielded: Option<Vec<f32>>,
}

pub struct Mixer {
    link: Option<Link>,
    context: ContextRc,
    main_loop: MainLoopRc,
    queue: Queue,
    world: World,
    retry: Instant,
    motions: BTreeMap<u64, Motion>,
    watched: BTreeSet<u64>,
    /// Mesures refusées, à ne pas relancer tout de suite.
    refused: HashMap<u64, Instant>,
    changed: bool,
    errors: Vec<String>,
}

fn dict(props: &DictRef) -> Props {
    props.iter().map(|(key, value)| (key.to_owned(), value.to_owned())).collect()
}

fn readable(params: &[ParamInfo]) -> Vec<(u32, bool)> {
    let read = params.iter().filter(|p| p.flags().contains(ParamInfoFlags::READ));
    read.map(|p| (p.id().as_raw(), p.flags().contains(ParamInfoFlags::SERIAL))).collect()
}

fn value_of(param: Option<&Pod>) -> Option<Value> {
    PodDeserializer::deserialize_any_from(param?.as_bytes()).ok().map(|(_, value)| value)
}

impl Mixer {
    pub fn new() -> anyhow::Result<Self> {
        pipewire::init();
        let main_loop = MainLoopRc::new(None).context("boucle PipeWire")?;
        let context = ContextRc::new(&main_loop, None).context("contexte PipeWire")?;
        let mut mixer = Self {
            link: None,
            context,
            main_loop,
            queue: Queue::default(),
            world: World::default(),
            retry: Instant::now(),
            motions: BTreeMap::new(),
            watched: BTreeSet::new(),
            refused: HashMap::new(),
            changed: true,
            errors: Vec::new(),
        };
        mixer.connect();
        Ok(mixer)
    }

    /// Boucle d'événements, pour y ajouter d'autres sources.
    pub fn main_loop(&self) -> MainLoopRc {
        self.main_loop.clone()
    }

    pub fn connected(&self) -> bool {
        self.link.is_some()
    }

    /// Vrai quand tout ce que PipeWire a annoncé est lu.
    pub fn settled(&self) -> bool {
        self.link.as_ref().is_some_and(|link| link.waiting.is_empty() && !link.sync_needed)
    }

    pub fn snapshot(&self) -> Snapshot {
        self.world.snapshot()
    }

    /// Vrai si l'état a changé depuis le dernier appel.
    pub fn take_change(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Refus reçus de PipeWire depuis le dernier appel.
    pub fn take_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.errors)
    }

    // --- Boucle --------------------------------------------------------------------------

    /// Attend un événement, `limit` au plus, puis l'applique.
    pub fn turn(&mut self, limit: Duration) {
        let now = Instant::now();
        let deadline = self.deadline().map_or(limit, |at| at.saturating_duration_since(now).min(limit));
        // Arrondi vers le haut : une attente de moins d'une milliseconde tournerait à vide.
        let wait = Duration::from_millis(u64::try_from(deadline.as_micros().div_ceil(1000)).unwrap_or(1000));
        self.main_loop.loop_().iterate(Timeout::Finite(wait));
        self.drain();
        self.reconnect();
        self.advance();
        self.measure();
        self.synchronise();
    }

    /// Prochaine échéance, en dehors des événements.
    fn deadline(&self) -> Option<Instant> {
        let motions = self.motions.values().map(|m| m.expires.unwrap_or(m.next));
        let retry = self.link.is_none().then_some(self.retry);
        let refused = self.refused.values().copied();
        motions.chain(retry).chain(refused).min()
    }

    /// Attend que l'état soit complet.
    pub fn settle(&mut self, within: Duration) -> anyhow::Result<()> {
        let end = Instant::now() + within;
        while !self.settled() {
            let left = end.saturating_duration_since(Instant::now());
            if self.link.is_none() {
                bail!("PipeWire ne répond pas (voir hdg-audio doctor)");
            }
            if left.is_zero() {
                bail!("PipeWire est trop lent à répondre (voir hdg-audio doctor)");
            }
            self.turn(left);
        }
        Ok(())
    }

    /// Attend la fin des changements de volume et leur prise en compte.
    pub fn finish(&mut self, within: Duration) -> anyhow::Result<()> {
        let end = Instant::now() + within;
        while !self.motions.is_empty() && self.link.is_some() && Instant::now() < end {
            self.turn(end.saturating_duration_since(Instant::now()));
        }
        if let Some(link) = &mut self.link {
            link.sync_needed = true;
        }
        self.synchronise();
        self.settle(end.saturating_duration_since(Instant::now()).max(Duration::from_millis(200)))?;
        match self.take_errors().into_iter().next() {
            Some(error) => bail!(error),
            None => Ok(()),
        }
    }

    // --- Connexion -----------------------------------------------------------------------

    fn connect(&mut self) {
        self.retry = Instant::now() + RETRY;
        let props = properties! { "application.name" => "hdg-audio", "application.id" => "hdg-audio" };
        let Ok(core) = self.context.connect_rc(Some(props)) else { return };
        let listener = {
            let (info, done, error) = (self.queue.clone(), self.queue.clone(), self.queue.clone());
            core.add_listener_local()
                .info(move |i| info.borrow_mut().push_back(Event::Version(i.version().to_owned())))
                .done(move |_, seq| done.borrow_mut().push_back(Event::Done(seq.seq())))
                .error(move |id, _, code, text| {
                    error.borrow_mut().push_back(Event::Error { id, code, text: text.to_owned() });
                })
                .register()
        };
        let Ok(registry) = core.get_registry_rc() else { return };
        let globals = {
            let (added, removed) = (self.queue.clone(), self.queue.clone());
            registry
                .add_listener_local()
                .global(move |global| added.borrow_mut().push_back(Event::Global(global.to_owned())))
                .global_remove(move |id| removed.borrow_mut().push_back(Event::Gone(id)))
                .register()
        };
        self.link = Some(Link {
            meters: HashMap::new(),
            bound: HashMap::new(),
            metadata: None,
            registry: (globals, registry),
            _listener: listener,
            core,
            serials: HashMap::new(),
            pending: HashMap::new(),
            asked: Vec::new(),
            waiting: VecDeque::new(),
            sync_needed: true,
        });
        self.synchronise();
    }

    fn disconnect(&mut self) {
        self.link = None;
        self.queue.borrow_mut().clear();
        self.world = World::default();
        // Un volume demandé avant la coupure ne doit pas s'appliquer à ce qui reviendra après.
        self.motions.clear();
        self.refused.clear();
        self.retry = Instant::now() + RETRY;
        self.changed = true;
    }

    fn reconnect(&mut self) {
        if self.link.is_none() && Instant::now() >= self.retry {
            self.connect();
        }
    }

    /// Demande à PipeWire de signaler la fin de ce qui a été demandé jusqu'ici.
    fn synchronise(&mut self) {
        let Some(link) = &mut self.link else { return };
        if !link.sync_needed {
            return;
        }
        link.sync_needed = false;
        if let Ok(seq) = link.core.sync(0) {
            link.waiting.push_back((seq.seq(), std::mem::take(&mut link.asked)));
        }
    }

    // --- Événements ----------------------------------------------------------------------

    fn drain(&mut self) {
        loop {
            let event = self.queue.borrow_mut().pop_front();
            let Some(event) = event else { break };
            self.apply(event);
        }
    }

    fn apply(&mut self, event: Event) {
        match event {
            Event::Version(version) => {
                self.world.version = version;
                self.changed = true;
            }
            Event::Done(seq) => self.commit(seq),
            Event::Error { id: 0, code: EPIPE, .. } => self.disconnect(),
            // Un objet disparu entre la demande et sa réception n'est pas une erreur.
            Event::Error { code: -2, .. } => {}
            Event::Error { code, text, .. } => {
                let reason = match code {
                    -1 | -13 => "accès refusé".to_owned(),
                    _ => text,
                };
                self.errors.push(format!("PipeWire a refusé : {reason}"));
            }
            Event::Global(global) => self.discover(&global),
            Event::Gone(id) => self.forget(id),
            Event::Info { id, props, params, running } => self.inform(id, props, &params, running),
            Event::Param { id, kind, value } => {
                if let Some(link) = &mut self.link
                    && let Some(pending) = link.pending.get_mut(&(id, kind))
                {
                    pending.values.push(value);
                }
            }
            Event::Metadata { subject, key, value } => {
                let metadata = &mut self.world.metadata;
                match (key, value) {
                    (Some(key), Some(value)) => drop(metadata.insert((subject, key), value)),
                    (Some(key), None) => drop(metadata.remove(&(subject, key))),
                    (None, _) => metadata.retain(|(of, _), _| *of != subject),
                }
                self.changed = true;
            }
        }
    }

    fn discover(&mut self, global: &GlobalObject<PropertiesBox>) {
        let Some(link) = &mut self.link else { return };
        let id = global.id;
        let props = global.props.as_ref().map(|p| dict(p.dict())).unwrap_or_default();
        let get = |key: &str| props.get(key).map(String::as_str);
        let number = |key: &str| get(key).and_then(|value| value.parse().ok());
        let serial = get("object.serial").and_then(|value| value.parse().ok()).unwrap_or(u64::from(id));
        let registry = &link.registry.1;
        let bound = match global.type_ {
            ObjectType::Node if get("media.class").is_some_and(|class| class.contains("Audio")) => {
                let Ok(node) = registry.bind::<Node, _>(global) else { return };
                let (info, param) = (self.queue.clone(), self.queue.clone());
                let listener = node
                    .add_listener_local()
                    .info(move |i| {
                        info.borrow_mut().push_back(Event::Info {
                            id,
                            props: i.props().map(dict),
                            params: readable(i.params()),
                            running: matches!(i.state(), NodeState::Running),
                        });
                    })
                    .param(move |_, kind, _, _, value| {
                        if let Some(value) = value_of(value) {
                            let kind = kind.as_raw();
                            param.borrow_mut().push_back(Event::Param { id, kind, value });
                        }
                    })
                    .register();
                self.world.nodes.insert(id, world::Node { serial, props, ..world::Node::default() });
                Bound::Node(listener, node)
            }
            ObjectType::Device if get("media.class") == Some("Audio/Device") => {
                let Ok(device) = registry.bind::<Device, _>(global) else { return };
                let (info, param) = (self.queue.clone(), self.queue.clone());
                let listener = device
                    .add_listener_local()
                    .info(move |i| {
                        info.borrow_mut().push_back(Event::Info {
                            id,
                            props: i.props().map(dict),
                            params: readable(i.params()),
                            running: false,
                        });
                    })
                    .param(move |_, kind, _, _, value| {
                        if let Some(value) = value_of(value) {
                            let kind = kind.as_raw();
                            param.borrow_mut().push_back(Event::Param { id, kind, value });
                        }
                    })
                    .register();
                self.world.devices.insert(id, world::Device { serial, props, ..world::Device::default() });
                Bound::Device(listener, device)
            }
            ObjectType::Metadata if get("metadata.name") == Some("default") => {
                let Ok(metadata) = registry.bind::<Metadata, _>(global) else { return };
                let queue = self.queue.clone();
                let listener = metadata
                    .add_listener_local()
                    .property(move |subject, key, _, value| {
                        let (key, value) = (key.map(str::to_owned), value.map(str::to_owned));
                        queue.borrow_mut().push_back(Event::Metadata { subject, key, value });
                        0
                    })
                    .register();
                link.metadata = Some(id);
                Bound::Metadata(listener, metadata)
            }
            ObjectType::Link => {
                if let (Some(from), Some(to)) = (number("link.output.node"), number("link.input.node")) {
                    self.world.links.insert(id, (from, to));
                    self.changed = true;
                }
                return;
            }
            ObjectType::Client => {
                if get("application.name").is_some_and(|name| name.starts_with("WirePlumber")) {
                    self.world.managers.push(id);
                    self.changed = true;
                }
                return;
            }
            _ => return,
        };
        link.bound.insert(id, bound);
        link.sync_needed = true;
        self.changed = true;
    }

    fn forget(&mut self, id: u32) {
        let Some(link) = &mut self.link else { return };
        link.bound.remove(&id);
        link.serials.retain(|(of, _), _| *of != id);
        link.pending.retain(|(of, _), _| *of != id);
        if link.metadata == Some(id) {
            link.metadata = None;
            self.world.metadata.clear();
        }
        self.world.links.remove(&id);
        self.world.managers.retain(|manager| *manager != id);
        self.world.devices.remove(&id);
        if let Some(node) = self.world.nodes.remove(&id) {
            self.motions.remove(&node.serial);
        }
        self.changed = true;
    }

    fn inform(&mut self, id: u32, props: Option<Props>, params: &[(u32, bool)], running: bool) {
        let Some(link) = &mut self.link else { return };
        if let Some(node) = self.world.nodes.get_mut(&id) {
            node.running = running;
            node.props.extend(props.unwrap_or_default());
        } else if let Some(device) = self.world.devices.get_mut(&id) {
            device.props.extend(props.unwrap_or_default());
        }
        self.changed = true;
        for (kind, serial) in params {
            if link.serials.insert((id, *kind), *serial) != Some(*serial) {
                link.read(id, *kind);
            }
        }
    }

    /// Les réponses demandées avant la synchronisation `seq` sont toutes arrivées.
    fn commit(&mut self, seq: i32) {
        let Some(link) = &mut self.link else { return };
        let mut ready = Vec::new();
        while link.waiting.front().is_some_and(|(at, _)| *at <= seq) {
            ready.extend(link.waiting.pop_front().into_iter().flat_map(|(_, asked)| asked));
        }
        for (id, kind) in ready {
            // Absent si l'objet a disparu.
            let Some(Pending { values, again, empty }) = link.pending.remove(&(id, kind)) else { continue };
            let doubtful = values.is_empty() && empty < EMPTY;
            if again || doubtful {
                link.read(id, kind);
            }
            if doubtful {
                if let Some(pending) = link.pending.get_mut(&(id, kind)) {
                    pending.empty = empty + 1;
                }
                continue;
            }
            if let Some(node) = self.world.nodes.get_mut(&id) {
                // Un nœud annonce ses volumes parmi d'autres propriétés, parfois en plusieurs objets.
                node.levels = values.into_iter().filter_map(pod::levels).find(|l| !l.volumes.is_empty());
            } else if let Some(device) = self.world.devices.get_mut(&id) {
                let mut values = values.into_iter();
                match ParamType::from_raw(kind) {
                    ParamType::EnumProfile => device.profiles = values.filter_map(pod::profile).collect(),
                    ParamType::Profile => device.active = values.find_map(pod::profile).map(|p| p.index),
                    ParamType::EnumRoute => device.routes = values.filter_map(pod::route).collect(),
                    _ => device.active_routes = values.filter_map(pod::route).collect(),
                }
            }
            self.changed = true;
        }
        self.check_motions();
    }

    // --- Volume --------------------------------------------------------------------------

    /// Abandonne une hausse dès que le volume observé vient d'ailleurs, ou que le port a changé : le
    /// nouveau port a son propre volume.
    fn check_motions(&mut self) {
        let world = &self.world;
        let now = Instant::now();
        let mut restored = Vec::new();
        self.motions.retain(|serial, motion| {
            let Some((_, node)) = world.node(*serial) else { return false };
            let Some((seen, _)) = world.channels(node) else { return false };
            if world.control(node) != motion.control {
                return false;
            }
            if let Some(theirs) = &motion.yielded {
                if motion.ramp.echoes(&seen) {
                    let volumes = theirs.iter().map(|v| volume::to_linear(*v)).collect();
                    restored.push((*serial, motion.control.clone(), Change::Volumes(volumes)));
                    return false;
                }
                return seen == *theirs;
            }
            if !motion.ramp.explains(&seen) {
                motion.expires = Some(now + ECHO);
                motion.yielded = Some(seen);
                return true;
            }
            if seen != motion.seen {
                // L'écho est revenu : plus d'attente au-delà du rythme normal.
                motion.seen = seen;
                motion.next = motion.next.min(motion.sent + volume::STEP_EVERY);
            }
            !motion.ramp.confirmed(&motion.seen)
        });
        for (serial, control, change) in restored {
            self.send(serial, &control, &change);
        }
    }

    fn advance(&mut self) {
        let now = Instant::now();
        self.motions.retain(|_, motion| motion.expires.is_none_or(|at| at > now));
        let mut due = Vec::new();
        for (serial, motion) in &mut self.motions {
            if motion.expires.is_none() && motion.next <= now {
                let volumes: Vec<_> = motion.ramp.advance().iter().map(|v| volume::to_linear(*v)).collect();
                due.push((*serial, motion.control.clone(), Change::Volumes(volumes)));
                motion.sent = now;
                motion.next = now + PATIENCE;
                motion.expires = motion.ramp.finished().then(|| now + ECHO);
            }
        }
        for (serial, control, change) in due {
            self.send(serial, &control, &change);
        }
    }

    fn send(&self, serial: u64, control: &Control, change: &Change) {
        let Some(link) = &self.link else { return };
        match control {
            Control::Route { device, index, port } => {
                if let Some(Bound::Device(_, device)) = link.bound.get(device) {
                    set_param(&pod::set_route(*index, *port, Some(change)), |pod| {
                        device.set_param(ParamType::Route, 0, pod);
                    });
                }
            }
            Control::Node => {
                if let Some((id, _)) = self.world.node(serial)
                    && let Some(Bound::Node(_, node)) = link.bound.get(&id)
                {
                    set_param(&pod::node_props(change), |pod| node.set_param(ParamType::Props, 0, pod));
                }
            }
        }
    }

    fn find_node(&self, serial: u64) -> anyhow::Result<(u32, &world::Node)> {
        self.world.node(serial).context("cet objet a disparu")
    }

    /// Change un volume. Une hausse est étalée : [`Self::turn`] envoie les étapes.
    pub fn set_volume(&mut self, serial: u64, wanted: &Volume) -> anyhow::Result<()> {
        let (_, node) = self.find_node(serial)?;
        let (seen, sides) = self.world.channels(node).context("volume pas encore connu")?;
        anyhow::ensure!(!seen.is_empty(), "cet objet n'a pas de volume");
        let control = self.world.control(node);
        let names = self.world.channel_names(node);
        // Tant qu'une demande est en route, l'état observé retarde sur elle.
        // Après l'intervention de quelqu'un d'autre, c'est de nouveau l'état observé qui compte.
        let current = |m: &Motion| m.control == control && m.yielded.is_none();
        let moving = self.motions.get(&serial).filter(|m| current(m) && m.ramp.target().len() == seen.len());
        let base = moving.map_or(seen.as_slice(), |m| m.ramp.target());
        #[allow(clippy::cast_precision_loss)]
        let share = |percent: u32| (percent as f32 / 100.0).min(volume::MAX);
        let target = match wanted {
            Volume::To(percent) => volume::scaled(base, share(*percent)),
            Volume::By(points) => {
                let now = volume::percent(volume::overall(base));
                volume::scaled(base, share(now.saturating_add_signed(*points)))
            }
            Volume::Balance(balance) => volume::balanced(base, &sides, *balance),
            Volume::Channels(changes) => {
                let mut target = base.to_vec();
                for (name, percent) in changes {
                    let rank = names.iter().position(|n| n.eq_ignore_ascii_case(name));
                    let rank = rank.with_context(|| {
                        format!("canal « {name} » inconnu, choix possibles : {}", names.join(", "))
                    })?;
                    target[rank] = share(*percent);
                }
                target
            }
        };
        if let Some(motion) = self.motions.get_mut(&serial)
            && current(motion)
            && motion.ramp.retarget(target.clone())
        {
            motion.expires = None;
        } else {
            let ramp = Ramp::new(&seen, target).context("cet objet n'a pas de volume")?;
            let now = Instant::now();
            let motion = Motion { ramp, control, sent: now, next: now, expires: None, seen, yielded: None };
            self.motions.insert(serial, motion);
        }
        self.advance();
        Ok(())
    }

    pub fn set_mute(&mut self, serial: u64, mute: bool) -> anyhow::Result<()> {
        let (_, node) = self.find_node(serial)?;
        let control = self.world.control(node);
        self.send(serial, &control, &Change::Mute(mute));
        Ok(())
    }

    // --- Choix ---------------------------------------------------------------------------

    fn metadata(&self) -> anyhow::Result<&Metadata> {
        let link = self.link.as_ref().context("PipeWire ne répond pas")?;
        match link.metadata.and_then(|id| link.bound.get(&id)) {
            Some(Bound::Metadata(_, metadata)) => Ok(metadata),
            _ => bail!("WirePlumber ne répond pas (voir hdg-audio doctor)"),
        }
    }

    /// Choisit la sortie ou le micro par défaut.
    pub fn set_default(&mut self, serial: u64) -> anyhow::Result<()> {
        let (_, node) = self.find_node(serial)?;
        let key = match node.role() {
            Some(Role::Output) => "default.configured.audio.sink",
            Some(Role::Input) => "default.configured.audio.source",
            _ => bail!("seule une sortie ou une entrée peut être choisie par défaut"),
        };
        let name = node.props.get("node.name").context("ce périphérique n'a pas de nom")?;
        let value = serde_json::json!({ "name": name }).to_string();
        self.metadata()?.set_property(0, key, Some("Spa:String:JSON"), Some(&value));
        Ok(())
    }

    /// Place un flux sur un périphérique, ou le laisse suivre le choix par défaut avec `None`.
    pub fn move_app(&mut self, serial: u64, to: Option<u64>) -> anyhow::Result<()> {
        let (id, node) = self.find_node(serial)?;
        let wanted = match node.role() {
            Some(Role::Playback) => Role::Output,
            Some(Role::Capture) => Role::Input,
            _ => bail!("seule une application peut être déplacée"),
        };
        let fixed = |key: &str| node.props.get(key).is_some_and(|v| v == "true");
        anyhow::ensure!(
            !fixed("node.dont-move") && !fixed("node.dont-reconnect"),
            "cette application interdit de la déplacer"
        );
        let (object, legacy) = match to {
            None => ("-1".to_owned(), "-1".to_owned()),
            Some(target) => {
                let (target_id, target_node) = self.find_node(target)?;
                // Une application peut aussi enregistrer ce qui sort d'une sortie.
                let role = target_node.role();
                let monitor = wanted == Role::Input && role == Some(Role::Output);
                anyhow::ensure!(
                    role == Some(wanted) || monitor,
                    "une lecture va vers une sortie, un enregistrement vient d'une entrée"
                );
                (target.to_string(), target_id.to_string())
            }
        };
        let metadata = self.metadata()?;
        // `target.node` est l'ancienne clé, que pipewire-pulse écrit aussi.
        metadata.set_property(id, "target.node", Some("Spa:Id"), Some(&legacy));
        metadata.set_property(id, "target.object", Some("Spa:Id"), Some(&object));
        Ok(())
    }

    /// Choisit un profil de carte, par son nom ou par son libellé.
    pub fn set_profile(&mut self, serial: u64, wanted: &str) -> anyhow::Result<()> {
        let snapshot = self.snapshot();
        let (id, device) = self.world.device(serial).context("cette carte a disparu")?;
        let shown = snapshot.card(serial).map(|c| c.profiles.as_slice()).unwrap_or_default();
        let named = shown.iter().find(|p| p.label.eq_ignore_ascii_case(wanted)).map(|p| p.name.as_str());
        let find = |name: &str| device.profiles.iter().find(|p| p.name == name);
        let profile = find(wanted).or_else(|| find(named?)).with_context(|| {
            let names: Vec<_> = shown.iter().map(|p| p.name.as_str()).collect();
            format!("profil « {wanted} » inconnu, choix possibles : {}", names.join(", "))
        })?;
        anyhow::ensure!(
            !profile.unavailable,
            "le profil « {wanted} » n'est pas disponible : rien n'est branché"
        );
        let link = self.link.as_ref().context("PipeWire ne répond pas")?;
        if let Some(Bound::Device(_, device)) = link.bound.get(&id) {
            set_param(&pod::set_profile(profile.index), |pod| device.set_param(ParamType::Profile, 0, pod));
        }
        Ok(())
    }

    /// Choisit le port d'une sortie ou d'une entrée. Le volume propre à ce port revient avec lui.
    pub fn set_port(&mut self, serial: u64, wanted: &str) -> anyhow::Result<()> {
        let (_, node) = self.find_node(serial)?;
        let ports = self.world.ports(node);
        anyhow::ensure!(!ports.is_empty(), "ce périphérique n'a pas de port à choisir");
        let port = ports.iter().find(|p| p.name == wanted || p.description.eq_ignore_ascii_case(wanted));
        let port = port.with_context(|| {
            let names: Vec<_> = ports.iter().map(|p| p.name.as_str()).collect();
            format!("port « {wanted} » inconnu, choix possibles : {}", names.join(", "))
        })?;
        let get = |key: &str| node.props.get(key).and_then(|v| v.parse::<i32>().ok());
        let (Some(card), Some(device)) = (get("device.id"), get("card.profile.device")) else {
            bail!("ce périphérique n'a pas de carte")
        };
        let link = self.link.as_ref().context("PipeWire ne répond pas")?;
        if let Some(Bound::Device(_, bound)) = u32::try_from(card).ok().and_then(|id| link.bound.get(&id)) {
            set_param(&pod::set_route(port.index, device, None), |pod| {
                bound.set_param(ParamType::Route, 0, pod);
            });
        }
        Ok(())
    }

    // --- Niveaux -------------------------------------------------------------------------

    /// Objets dont le niveau est affiché. Une liste vide arrête toute mesure.
    pub fn watch(&mut self, serials: BTreeSet<u64>) {
        self.watched = serials;
        self.refused.clear();
        self.measure();
    }

    pub fn watching(&self) -> bool {
        self.link.as_ref().is_some_and(|link| !link.meters.is_empty())
    }

    /// Nœud à mesurer pour un objet : le niveau d'un enregistrement est celui de sa source.
    fn measured(&self, serial: u64) -> Option<(u64, Role)> {
        let (id, node) = self.world.node(serial)?;
        match node.role()? {
            Role::Capture => {
                let source = self.world.linked(id, true)?;
                Some((source.serial, source.role()?))
            }
            role => Some((serial, role)),
        }
    }

    fn measure(&mut self) {
        let now = Instant::now();
        self.refused.retain(|_, until| *until > now);
        let wanted: BTreeMap<u64, Role> =
            self.watched.iter().filter_map(|serial| self.measured(*serial)).collect();
        // Le plan des canaux vient du volume. Il peut changer : un nœud commence souvent en stéréo.
        let world = &self.world;
        let map = |serial: u64| {
            let (_, node) = world.node(serial)?;
            let levels = world.levels(node)?;
            Some(if levels.map.is_empty() { vec![3, 4] } else { levels.map.clone() })
        };
        let Some(link) = &mut self.link else { return };
        link.meters.retain(|serial, meter| {
            if meter.failed() {
                self.refused.insert(*serial, now + RETRY);
            }
            !meter.failed() && wanted.contains_key(serial) && map(*serial).is_some_and(|m| m == meter.map)
        });
        for (serial, role) in wanted {
            if link.meters.contains_key(&serial) || self.refused.contains_key(&serial) {
                continue;
            }
            let Some(map) = map(serial) else { continue };
            // Mesurer une sortie ne l'empêche pas de s'endormir. Un micro affiché, lui, est ouvert :
            // c'est le seul moyen de voir qu'il capte.
            let passive = role != Role::Input;
            match Meter::new(&link.core, serial, map, role == Role::Output, passive) {
                Ok(meter) => drop(link.meters.insert(serial, meter)),
                Err(_) => drop(self.refused.insert(serial, now + RETRY)),
            }
        }
    }

    /// Niveaux des objets surveillés depuis le dernier appel, par canal, sur l'échelle des volumes.
    pub fn levels(&mut self) -> BTreeMap<u64, Vec<f32>> {
        let Some(link) = &self.link else { return BTreeMap::new() };
        let peaks: HashMap<u64, Vec<f32>> = link
            .meters
            .iter()
            .map(|(serial, meter)| (*serial, meter.take().into_iter().map(volume::from_linear).collect()))
            .collect();
        let level = |serial: &u64| {
            let (measured, _) = self.measured(*serial)?;
            Some((*serial, peaks.get(&measured)?.clone()))
        };
        self.watched.iter().filter_map(level).collect()
    }
}

fn set_param(bytes: &[u8], send: impl FnOnce(&Pod)) {
    if let Some(pod) = Pod::from_bytes(bytes) {
        send(pod);
    }
}
