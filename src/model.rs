//! Ce que voient la ligne de commande et la fenêtre : le même état, au même format JSON.

use serde::Serialize;

/// État complet du son à un instant donné.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Snapshot {
    /// Faux quand PipeWire tourne sans WirePlumber : rien n'est alors relié ni mémorisé.
    pub wireplumber: bool,
    /// Version du serveur PipeWire.
    pub pipewire: String,
    pub outputs: Vec<Endpoint>,
    pub inputs: Vec<Endpoint>,
    pub apps: Vec<App>,
    pub cards: Vec<Card>,
}

/// Volume d'un périphérique ou d'une application.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Sound {
    pub muted: bool,
    /// Pourcentage du canal le plus fort. Absent tant que l'objet n'a pas annoncé de volume.
    pub volume: Option<u32>,
    /// De −100 (gauche) à 100 (droite). Absente sans canal gauche et droit.
    pub balance: Option<i32>,
    pub channels: Vec<Channel>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Channel {
    /// Nom court de PipeWire : FL, FR, LFE…
    pub name: String,
    pub label: String,
    pub volume: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Speaker,
    Headphones,
    Headset,
    Hdmi,
    Digital,
    Microphone,
    Webcam,
    Virtual,
    Card,
}

/// Sortie ou entrée.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Endpoint {
    /// Identifiant de PipeWire, celui de `wpctl`. Il est réutilisé après une disparition.
    pub id: u32,
    /// Numéro jamais réutilisé tant que PipeWire tourne.
    pub serial: u64,
    /// Nom technique, stable d'une session à l'autre.
    pub name: String,
    pub label: String,
    pub kind: Kind,
    pub bluetooth: bool,
    pub default: bool,
    /// Vrai pendant qu'une application s'en sert.
    pub running: bool,
    #[serde(flatten)]
    pub sound: Sound,
    /// Carte dont dépend ce périphérique.
    pub card: Option<u64>,
    pub ports: Vec<Port>,
}

/// Flux d'une application.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct App {
    pub id: u32,
    pub serial: u64,
    /// Nom de l'application.
    pub label: String,
    /// Ce qu'elle joue ou enregistre.
    pub title: String,
    /// Vrai pour un enregistrement, faux pour une lecture.
    pub capture: bool,
    pub running: bool,
    #[serde(flatten)]
    pub sound: Sound,
    /// Périphérique auquel le flux est relié.
    pub device: Option<u64>,
    /// Vrai s'il suit le périphérique par défaut, faux s'il a été placé sur un autre.
    pub follows_default: bool,
    pub movable: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Card {
    pub id: u32,
    pub serial: u64,
    pub name: String,
    pub label: String,
    pub kind: Kind,
    pub bluetooth: bool,
    pub profiles: Vec<Profile>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Profile {
    pub name: String,
    pub label: String,
    pub active: bool,
    /// Faux si rien n'est branché sur ce que ce profil utilise.
    pub available: bool,
}

/// Prise ou transducteur d'une carte : casque, haut-parleurs, HDMI.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Port {
    pub name: String,
    pub label: String,
    pub active: bool,
    pub available: bool,
}

/// Objet désigné par l'utilisateur.
#[derive(Clone, Copy, Debug)]
pub enum Item<'a> {
    Endpoint(&'a Endpoint),
    App(&'a App),
    Card(&'a Card),
}

impl Item<'_> {
    pub fn serial(&self) -> u64 {
        match self {
            Self::Endpoint(e) => e.serial,
            Self::App(a) => a.serial,
            Self::Card(c) => c.serial,
        }
    }

    pub fn id(&self) -> u32 {
        match self {
            Self::Endpoint(e) => e.id,
            Self::App(a) => a.id,
            Self::Card(c) => c.id,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Endpoint(e) => &e.label,
            Self::App(a) => &a.label,
            Self::Card(c) => &c.label,
        }
    }

    pub fn sound(&self) -> Option<&Sound> {
        match self {
            Self::Endpoint(e) => Some(&e.sound),
            Self::App(a) => Some(&a.sound),
            Self::Card(_) => None,
        }
    }

    /// Autres textes qui désignent l'objet.
    fn alias(&self) -> &str {
        match self {
            Self::Endpoint(e) => &e.name,
            Self::App(a) => &a.title,
            Self::Card(c) => &c.name,
        }
    }
}

/// Catégories d'objets qu'une commande accepte.
#[derive(Clone, Copy, Debug)]
pub struct Scope {
    pub endpoints: bool,
    pub apps: bool,
    pub cards: bool,
}

impl Scope {
    pub const SOUND: Self = Self { endpoints: true, apps: true, cards: false };
    pub const ENDPOINTS: Self = Self { endpoints: true, apps: false, cards: false };
    pub const APPS: Self = Self { endpoints: false, apps: true, cards: false };
    pub const CARDS: Self = Self { endpoints: false, apps: false, cards: true };
    pub const ALL: Self = Self { endpoints: true, apps: true, cards: true };
}

impl Snapshot {
    pub fn default_output(&self) -> Option<&Endpoint> {
        self.outputs.iter().find(|e| e.default)
    }

    pub fn default_input(&self) -> Option<&Endpoint> {
        self.inputs.iter().find(|e| e.default)
    }

    pub fn endpoint(&self, serial: u64) -> Option<&Endpoint> {
        self.outputs.iter().chain(&self.inputs).find(|e| e.serial == serial)
    }

    pub fn app(&self, serial: u64) -> Option<&App> {
        self.apps.iter().find(|a| a.serial == serial)
    }

    pub fn card(&self, serial: u64) -> Option<&Card> {
        self.cards.iter().find(|c| c.serial == serial)
    }

    fn items(&self, scope: Scope) -> Vec<Item<'_>> {
        let endpoints = self.outputs.iter().chain(&self.inputs).map(Item::Endpoint);
        let (apps, cards) = (self.apps.iter().map(Item::App), self.cards.iter().map(Item::Card));
        endpoints
            .filter(|_| scope.endpoints)
            .chain(apps.filter(|_| scope.apps))
            .chain(cards.filter(|_| scope.cards))
            .collect()
    }

    /// Objets désignés par `sortie`, `micro`, un identifiant, un nom ou une partie d'un nom. Plusieurs
    /// flux d'une même application comptent pour un seul choix.
    pub fn find(&self, wanted: &str, scope: Scope) -> anyhow::Result<Vec<Item<'_>>> {
        let lower = wanted.trim().to_lowercase();
        anyhow::ensure!(!lower.is_empty(), "un nom vide ne désigne rien");
        if scope.endpoints {
            let (found, missing) = match lower.as_str() {
                "sortie" | "output" => (Some(self.default_output()), "aucune sortie"),
                "micro" | "entrée" | "entree" | "input" => (Some(self.default_input()), "aucun micro"),
                _ => (None, ""),
            };
            if let Some(found) = found {
                let found = found.ok_or_else(|| anyhow::anyhow!("{missing} (voir hdg-audio doctor)"))?;
                return Ok(vec![Item::Endpoint(found)]);
            }
        }
        let items = self.items(scope);
        let pick = |accept: &dyn Fn(&Item<'_>) -> bool| -> Vec<Item<'_>> {
            items.iter().copied().filter(|item| accept(item)).collect()
        };
        let texts = |item: &Item<'_>| [item.label().to_lowercase(), item.alias().to_lowercase()];
        let tries = [
            pick(&|item| lower.parse() == Ok(item.id())),
            pick(&|item| texts(item).contains(&lower)),
            pick(&|item| texts(item).iter().any(|text| text.contains(&lower))),
        ];
        let found = tries.into_iter().find(|found| !found.is_empty()).unwrap_or_default();
        let one_app = || found.iter().all(|i| matches!(i, Item::App(_)) && i.label() == found[0].label());
        match found.len() {
            0 => anyhow::bail!("rien ne correspond à « {wanted} »"),
            1 => Ok(found),
            _ if one_app() => Ok(found),
            _ => {
                let names: Vec<_> = found.iter().map(|i| format!("{} ({})", i.label(), i.id())).collect();
                anyhow::bail!("« {wanted} » désigne plusieurs objets : {}", names.join(", "))
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn endpoint(id: u32, label: &str) -> Endpoint {
        Endpoint {
            id,
            serial: u64::from(id) + 1000,
            name: format!("alsa_output.{id}"),
            label: label.to_owned(),
            kind: Kind::Speaker,
            bluetooth: false,
            default: false,
            running: false,
            sound: Sound::default(),
            card: None,
            ports: Vec::new(),
        }
    }

    pub(crate) fn app(id: u32, label: &str, title: &str) -> App {
        App {
            id,
            serial: u64::from(id) + 1000,
            label: label.to_owned(),
            title: title.to_owned(),
            capture: false,
            running: true,
            sound: Sound::default(),
            device: None,
            follows_default: true,
            movable: true,
        }
    }

    fn sample() -> Snapshot {
        let mut speakers = endpoint(40, "Haut-parleurs");
        speakers.default = true;
        Snapshot {
            wireplumber: true,
            outputs: vec![speakers, endpoint(41, "Casque USB"), endpoint(42, "Casque")],
            apps: vec![
                app(60, "Firefox", "Concert"),
                app(61, "Firefox", "Entretien"),
                app(62, "mpv", "Casque en vitrine"),
            ],
            ..Snapshot::default()
        }
    }

    fn ids(found: &anyhow::Result<Vec<Item<'_>>>) -> Vec<u32> {
        found.as_ref().expect("trouvé").iter().map(Item::id).collect()
    }

    #[test]
    fn objects_are_found_by_role_id_or_name() {
        let state = sample();
        assert_eq!(ids(&state.find("sortie", Scope::SOUND)), [40]);
        assert_eq!(ids(&state.find("41", Scope::SOUND)), [41]);
        assert_eq!(ids(&state.find("haut", Scope::SOUND)), [40]);
        // Le nom exact l'emporte sur une partie d'un autre nom.
        assert_eq!(ids(&state.find("casque", Scope::ENDPOINTS)), [42]);
        assert_eq!(ids(&state.find("concert", Scope::SOUND)), [60]);
    }

    #[test]
    fn all_streams_of_one_app_answer_to_its_name() {
        assert_eq!(ids(&sample().find("firefox", Scope::SOUND)), [60, 61]);
    }

    #[test]
    fn doubts_and_absences_are_errors() {
        let state = sample();
        let error = |wanted, scope| state.find(wanted, scope).expect_err("refusé").to_string();
        assert!(error("casq", Scope::SOUND).contains("Casque USB (41), Casque (42)"));
        assert!(error("micro", Scope::SOUND).starts_with("aucun micro"));
        assert!(error("firefox", Scope::CARDS).contains("rien ne correspond"));
        assert!(error(" ", Scope::ALL).contains("vide"));
    }
}
