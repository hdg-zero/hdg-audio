/* Carte son simulée, pour essayer profils, ports et volumes matériels sans matériel.
 *
 *   carte interne | casque
 *
 * Comme WirePlumber le fait pour ALSA et BlueZ, ce programme exporte vers PipeWire un périphérique
 * (« Device ») avec ses profils et ses routes, puis crée les nœuds du profil actif. « interne » est
 * une carte à deux sorties sur le même nœud (haut-parleurs, casque), un HDMI et un micro ; « casque »
 * est un casque Bluetooth avec ses codecs.
 *
 * Commandes, une par ligne sur l'entrée standard :
 *   port NOM oui|non     branche ou débranche un port
 *   profil NOM oui|non   rend un profil disponible ou non
 */
#include <errno.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

#include <pipewire/pipewire.h>
#include <spa/monitor/device.h>
#include <spa/monitor/utils.h>
#include <spa/param/audio/raw.h>
#include <spa/param/param.h>
#include <spa/param/profile.h>
#include <spa/param/props.h>
#include <spa/param/route.h>
#include <spa/pod/builder.h>
#include <spa/pod/filter.h>
#include <spa/pod/parser.h>
#include <spa/support/loop.h>
#include <spa/utils/keys.h>
#include <spa/utils/result.h>
#include <spa/utils/string.h>

#define COUNT(array) (int)(sizeof(array) / sizeof((array)[0]))
#define DEVICES 3

struct profile {
	const char *name, *description;
	int priority;
	bool available;
	int devices[DEVICES]; /* -1 : fin de liste */
};

struct route {
	const char *name, *description, *type;
	enum spa_direction direction;
	int device, priority;
	enum spa_param_availability available;
	int profiles[8]; /* -1 : fin de liste */
	bool mute;
	float volumes[2];
};

struct node {
	const char *name, *description, *class;
};

struct model {
	const char *name, *description, *api, *form;
	struct profile *profiles;
	int n_profiles;
	struct route *routes;
	int n_routes;
	const struct node *nodes;
};

static struct profile card_profiles[] = {
	{ "off", "Off", 0, true, { -1 } },
	{ "output:analog-stereo+input:analog-stereo", "Duplex stéréo analogique", 6565, true, { 0, 2, -1 } },
	{ "output:hdmi-stereo", "Sortie Stéréo numérique (HDMI)", 5900, false, { 1, -1 } },
};
static struct route card_routes[] = {
	{ "analog-output-speaker", "Haut-parleurs", "speaker", SPA_DIRECTION_OUTPUT, 0, 100,
	  SPA_PARAM_AVAILABILITY_unknown, { 1, -1 }, false, { 0.064f, 0.064f } },
	{ "analog-output-headphones", "Casque", "headphones", SPA_DIRECTION_OUTPUT, 0, 99,
	  SPA_PARAM_AVAILABILITY_yes, { 1, -1 }, false, { 0.064f, 0.064f } },
	{ "hdmi-output-0", "HDMI / DisplayPort", "hdmi", SPA_DIRECTION_OUTPUT, 1, 59,
	  SPA_PARAM_AVAILABILITY_no, { 2, -1 }, false, { 0.064f, 0.064f } },
	{ "analog-input-internal-mic", "Micro interne", "mic", SPA_DIRECTION_INPUT, 2, 89,
	  SPA_PARAM_AVAILABILITY_unknown, { 1, -1 }, false, { 1.0f, 1.0f } },
};
static const struct node card_nodes[DEVICES] = {
	{ "alsa_output.simulee.analog-stereo", "Audio interne Stéréo analogique", "Audio/Sink" },
	{ "alsa_output.simulee.hdmi-stereo", "Audio interne Stéréo numérique (HDMI)", "Audio/Sink" },
	{ "alsa_input.simulee.analog-stereo", "Audio interne Stéréo analogique", "Audio/Source/Virtual" },
};

#define A2DP(codec) "High Fidelity Playback (A2DP Sink, codec " codec ")"
#define HFP(codec) "Headset Head Unit (HSP/HFP, codec " codec ")"
static struct profile headset_profiles[] = {
	{ "off", "Off", 0, true, { -1 } },
	{ "a2dp-sink", A2DP("LDAC"), 134, true, { 0, -1 } },
	{ "headset-head-unit", HFP("mSBC"), 7, true, { 0, 1, -1 } },
	{ "a2dp-sink-sbc", A2DP("SBC"), 18, true, { 0, -1 } },
	{ "a2dp-sink-aac", A2DP("AAC"), 20, true, { 0, -1 } },
	{ "a2dp-sink-ldac", A2DP("LDAC"), 22, true, { 0, -1 } },
	{ "headset-head-unit-cvsd", HFP("CVSD"), 2, true, { 0, 1, -1 } },
};
static struct route headset_routes[] = {
	{ "headset-output", "Casque", "headset", SPA_DIRECTION_OUTPUT, 0, 0,
	  SPA_PARAM_AVAILABILITY_yes, { 1, 2, 3, 4, 5, 6, -1 }, false, { 0.064f, 0.064f } },
	{ "headset-input", "Micro du casque", "headset", SPA_DIRECTION_INPUT, 1, 0,
	  SPA_PARAM_AVAILABILITY_yes, { 2, 6, -1 }, false, { 1.0f, 1.0f } },
};
static const struct node headset_nodes[DEVICES] = {
	{ "bluez_output.02_00_00_00_00_01.1", "Casque de salon", "Audio/Sink" },
	{ "bluez_input.02:00:00:00:00:01", "Casque de salon", "Audio/Source/Virtual" },
	{ NULL, NULL, NULL },
};

static struct model models[] = {
	{ "alsa_card.simulee", "Audio interne", "alsa", "internal", card_profiles, COUNT(card_profiles),
	  card_routes, COUNT(card_routes), card_nodes },
	{ "bluez_card.02_00_00_00_00_01", "Casque de salon", "bluez5", "headset", headset_profiles,
	  COUNT(headset_profiles), headset_routes, COUNT(headset_routes), headset_nodes },
};

struct card {
	struct spa_device device;
	struct spa_hook_list hooks;
	struct pw_main_loop *loop;
	struct pw_core *core;
	struct pw_proxy *exported;
	struct spa_hook exported_listener, core_listener;
	uint32_t id;
	struct model *model;
	int profile;
	bool profile_saved;
	int routes[DEVICES]; /* route active de chaque périphérique, -1 sans */
	bool route_saved[DEVICES];
	struct pw_proxy *nodes[DEVICES];
	struct spa_param_info params[4];
};

static bool contains(const int *list, int wanted)
{
	for (; *list >= 0; list++)
		if (*list == wanted)
			return true;
	return false;
}

/* Route la plus prioritaire d'un périphérique, parmi celles qui sont branchées. */
static int best_route(struct card *card, int device)
{
	int best = -1;
	for (int i = 0; i < card->model->n_routes; i++) {
		struct route *r = &card->model->routes[i];
		if (r->device != device || !contains(r->profiles, card->profile) ||
		    r->available == SPA_PARAM_AVAILABILITY_no)
			continue;
		if (best < 0 || r->priority > card->model->routes[best].priority)
			best = i;
	}
	return best;
}

static void emit_info(struct card *card, struct spa_hook_list *hooks, uint32_t changed)
{
	struct spa_dict_item items[] = {
		SPA_DICT_ITEM_INIT(PW_KEY_DEVICE_NAME, card->model->name),
		SPA_DICT_ITEM_INIT(PW_KEY_DEVICE_DESCRIPTION, card->model->description),
		SPA_DICT_ITEM_INIT(PW_KEY_DEVICE_API, card->model->api),
		SPA_DICT_ITEM_INIT(PW_KEY_DEVICE_FORM_FACTOR, card->model->form),
		SPA_DICT_ITEM_INIT(PW_KEY_MEDIA_CLASS, "Audio/Device"),
	};
	struct spa_dict dict = SPA_DICT_INIT_ARRAY(items);
	struct spa_device_info info = SPA_DEVICE_INFO_INIT();

	info.change_mask = SPA_DEVICE_CHANGE_MASK_PROPS | SPA_DEVICE_CHANGE_MASK_PARAMS;
	info.props = &dict;
	for (int i = 0; i < COUNT(card->params); i++)
		if (changed & (1u << i))
			card->params[i].flags ^= SPA_PARAM_INFO_SERIAL;
	info.params = card->params;
	info.n_params = COUNT(card->params);
	spa_device_emit(hooks, info, 0, &info);
}

enum { ENUM_PROFILE = 1 << 0, PROFILE = 1 << 1, ENUM_ROUTE = 1 << 2, ROUTE = 1 << 3 };

static void sync_nodes(struct card *card)
{
	const struct profile *profile = &card->model->profiles[card->profile];

	for (int i = 0; i < DEVICES; i++) {
		const struct node *node = &card->model->nodes[i];
		bool wanted = contains(profile->devices, i);

		if (wanted && card->nodes[i] == NULL && card->id != SPA_ID_INVALID) {
			struct pw_properties *props = pw_properties_new(
				PW_KEY_FACTORY_NAME, "support.null-audio-sink",
				PW_KEY_NODE_NAME, node->name,
				PW_KEY_NODE_DESCRIPTION, node->description,
				PW_KEY_NODE_NICK, card->model->api[0] == 'a' ? "ALC000 Analog" : NULL,
				PW_KEY_MEDIA_CLASS, node->class,
				PW_KEY_DEVICE_API, card->model->api,
				SPA_KEY_AUDIO_POSITION, "[ FL FR ]",
				"monitor.channel-volumes", "true",
				"device.routes", "1", NULL);
			pw_properties_setf(props, PW_KEY_DEVICE_ID, "%u", card->id);
			pw_properties_setf(props, "card.profile.device", "%d", i);
			card->nodes[i] = pw_core_create_object(card->core, "adapter", PW_TYPE_INTERFACE_Node,
							       PW_VERSION_NODE, &props->dict, 0);
			pw_properties_free(props);
		} else if (!wanted && card->nodes[i] != NULL) {
			pw_core_destroy(card->core, card->nodes[i]);
			card->nodes[i] = NULL;
		}
		card->routes[i] = wanted ? best_route(card, i) : -1;
		card->route_saved[i] = false;
	}
}

static struct spa_pod *build_profile(struct card *card, struct spa_pod_builder *b, uint32_t id, int index)
{
	const struct profile *p = &card->model->profiles[index];
	struct spa_pod_frame frame;

	spa_pod_builder_push_object(b, &frame, SPA_TYPE_OBJECT_ParamProfile, id);
	spa_pod_builder_add(b, SPA_PARAM_PROFILE_index, SPA_POD_Int(index),
			    SPA_PARAM_PROFILE_name, SPA_POD_String(p->name),
			    SPA_PARAM_PROFILE_description, SPA_POD_String(p->description),
			    SPA_PARAM_PROFILE_priority, SPA_POD_Int(p->priority),
			    SPA_PARAM_PROFILE_available,
			    SPA_POD_Id(p->available ? SPA_PARAM_AVAILABILITY_yes : SPA_PARAM_AVAILABILITY_no), 0);
	if (id == SPA_PARAM_Profile)
		spa_pod_builder_add(b, SPA_PARAM_PROFILE_save, SPA_POD_Bool(card->profile_saved), 0);
	return spa_pod_builder_pop(b, &frame);
}

static struct spa_pod *build_route(struct card *card, struct spa_pod_builder *b, uint32_t id, int index)
{
	const struct route *r = &card->model->routes[index];
	uint32_t map[2] = { SPA_AUDIO_CHANNEL_FL, SPA_AUDIO_CHANNEL_FR };
	struct spa_pod_frame frame, inner;
	int count = 0;

	while (r->profiles[count] >= 0)
		count++;
	spa_pod_builder_push_object(b, &frame, SPA_TYPE_OBJECT_ParamRoute, id);
	spa_pod_builder_add(b, SPA_PARAM_ROUTE_index, SPA_POD_Int(index),
			    SPA_PARAM_ROUTE_direction, SPA_POD_Id(r->direction),
			    SPA_PARAM_ROUTE_name, SPA_POD_String(r->name),
			    SPA_PARAM_ROUTE_description, SPA_POD_String(r->description),
			    SPA_PARAM_ROUTE_priority, SPA_POD_Int(r->priority),
			    SPA_PARAM_ROUTE_available, SPA_POD_Id(r->available), 0);
	spa_pod_builder_prop(b, SPA_PARAM_ROUTE_info, 0);
	spa_pod_builder_push_struct(b, &inner);
	spa_pod_builder_int(b, 1);
	spa_pod_builder_string(b, "port.type");
	spa_pod_builder_string(b, r->type);
	spa_pod_builder_pop(b, &inner);
	spa_pod_builder_add(b, SPA_PARAM_ROUTE_profiles,
			    SPA_POD_Array(sizeof(int), SPA_TYPE_Int, count, r->profiles),
			    SPA_PARAM_ROUTE_devices, SPA_POD_Array(sizeof(int), SPA_TYPE_Int, 1, &r->device), 0);
	if (id == SPA_PARAM_Route) {
		spa_pod_builder_add(b, SPA_PARAM_ROUTE_device, SPA_POD_Int(r->device),
				    SPA_PARAM_ROUTE_profile, SPA_POD_Int(card->profile), 0);
		spa_pod_builder_prop(b, SPA_PARAM_ROUTE_props, 0);
		spa_pod_builder_add_object(b, SPA_TYPE_OBJECT_Props, SPA_PARAM_Route,
			SPA_PROP_mute, SPA_POD_Bool(r->mute),
			SPA_PROP_channelVolumes, SPA_POD_Array(sizeof(float), SPA_TYPE_Float, 2, r->volumes),
			SPA_PROP_channelMap, SPA_POD_Array(sizeof(uint32_t), SPA_TYPE_Id, 2, map));
		spa_pod_builder_add(b, SPA_PARAM_ROUTE_save, SPA_POD_Bool(card->route_saved[r->device]), 0);
	}
	return spa_pod_builder_pop(b, &frame);
}

static int add_listener(void *object, struct spa_hook *listener, const struct spa_device_events *events,
			void *data)
{
	struct card *card = object;
	struct spa_hook_list save;

	spa_hook_list_isolate(&card->hooks, &save, listener, events, data);
	emit_info(card, &card->hooks, 0);
	spa_hook_list_join(&card->hooks, &save);
	return 0;
}

static int sync_device(void *object, int seq)
{
	struct card *card = object;
	spa_device_emit_result(&card->hooks, seq, 0, 0, NULL);
	return 0;
}

static int enum_params(void *object, int seq, uint32_t id, uint32_t start, uint32_t num,
		       const struct spa_pod *filter)
{
	struct card *card = object;
	struct spa_result_device_params result = { .id = id, .next = start };
	uint32_t count = 0;

	while (count < num) {
		uint8_t buffer[2048];
		struct spa_pod_builder b = SPA_POD_BUILDER_INIT(buffer, sizeof(buffer));
		struct spa_pod *param = NULL;
		int index = result.index = result.next++;

		switch (id) {
		case SPA_PARAM_EnumProfile:
			if (index >= card->model->n_profiles)
				return 0;
			param = build_profile(card, &b, id, index);
			break;
		case SPA_PARAM_Profile:
			if (index > 0)
				return 0;
			param = build_profile(card, &b, id, card->profile);
			break;
		case SPA_PARAM_EnumRoute:
			if (index >= card->model->n_routes)
				return 0;
			param = build_route(card, &b, id, index);
			break;
		case SPA_PARAM_Route:
			if (index >= DEVICES)
				return 0;
			if (card->routes[index] < 0)
				continue;
			param = build_route(card, &b, id, card->routes[index]);
			break;
		default:
			return -ENOENT;
		}
		uint8_t filtered[2048];
		struct spa_pod_builder f = SPA_POD_BUILDER_INIT(filtered, sizeof(filtered));
		if (spa_pod_filter(&f, &result.param, param, filter) < 0)
			continue;
		spa_device_emit_result(&card->hooks, seq, 0, SPA_RESULT_TYPE_DEVICE_PARAMS, &result);
		count++;
	}
	return 0;
}

static int set_param(void *object, uint32_t id, uint32_t flags, const struct spa_pod *param)
{
	struct card *card = object;
	int index = -1, device = -1;
	bool save = false;

	(void)flags;
	if (param == NULL)
		return 0;
	if (id == SPA_PARAM_Profile) {
		if (spa_pod_parse_object(param, SPA_TYPE_OBJECT_ParamProfile, NULL,
					 SPA_PARAM_PROFILE_index, SPA_POD_Int(&index),
					 SPA_PARAM_PROFILE_save, SPA_POD_OPT_Bool(&save)) < 0 ||
		    index < 0 || index >= card->model->n_profiles)
			return -EINVAL;
		card->profile_saved = save;
		if (index != card->profile) {
			card->profile = index;
			sync_nodes(card);
		}
		emit_info(card, &card->hooks, PROFILE | ROUTE | ENUM_ROUTE);
		return 0;
	}
	if (id == SPA_PARAM_Route) {
		struct spa_pod *props = NULL;
		if (spa_pod_parse_object(param, SPA_TYPE_OBJECT_ParamRoute, NULL,
					 SPA_PARAM_ROUTE_index, SPA_POD_Int(&index),
					 SPA_PARAM_ROUTE_device, SPA_POD_Int(&device),
					 SPA_PARAM_ROUTE_props, SPA_POD_OPT_Pod(&props),
					 SPA_PARAM_ROUTE_save, SPA_POD_OPT_Bool(&save)) < 0 ||
		    index < 0 || index >= card->model->n_routes || device < 0 || device >= DEVICES ||
		    card->model->routes[index].device != device)
			return -EINVAL;
		struct route *r = &card->model->routes[index];
		if (props != NULL) {
			struct spa_pod *volumes = NULL;
			bool mute = r->mute;
			spa_pod_parse_object(props, SPA_TYPE_OBJECT_Props, NULL,
					     SPA_PROP_mute, SPA_POD_OPT_Bool(&mute),
					     SPA_PROP_channelVolumes, SPA_POD_OPT_Pod(&volumes));
			r->mute = mute;
			if (volumes != NULL)
				spa_pod_copy_array(volumes, SPA_TYPE_Float, r->volumes, 2);
			/* Trace de chaque volume reçu, que les essais relisent. */
			printf("volume %s %.4f %.4f %s\n", r->name, cbrtf(r->volumes[0]), cbrtf(r->volumes[1]),
			       r->mute ? "muet" : "audible");
		}
		card->routes[device] = index;
		card->route_saved[device] = save;
		emit_info(card, &card->hooks, ROUTE);
		return 0;
	}
	return -ENOENT;
}

static const struct spa_device_methods device_methods = {
	SPA_VERSION_DEVICE_METHODS,
	.add_listener = add_listener,
	.sync = sync_device,
	.enum_params = enum_params,
	.set_param = set_param,
};

static void on_bound(void *data, uint32_t id)
{
	struct card *card = data;
	card->id = id;
	sync_nodes(card);
	emit_info(card, &card->hooks, ROUTE);
	printf("prête %u\n", id);
}

static const struct pw_proxy_events exported_events = { PW_VERSION_PROXY_EVENTS, .bound = on_bound };

static void on_error(void *data, uint32_t id, int seq, int res, const char *message)
{
	struct card *card = data;
	(void)seq;
	if (id == PW_ID_CORE && res == -EPIPE)
		pw_main_loop_quit(card->loop);
	else
		fprintf(stderr, "erreur %u : %s\n", id, message);
}

static const struct pw_core_events core_events = { PW_VERSION_CORE_EVENTS, .error = on_error };

static void on_input(void *data, int fd, uint32_t mask)
{
	struct card *card = data;
	char line[256], what[16], name[128], state[8];

	(void)fd;
	if ((mask & SPA_IO_IN) == 0 || fgets(line, sizeof(line), stdin) == NULL) {
		pw_main_loop_quit(card->loop);
		return;
	}
	if (sscanf(line, "%15s %127s %7s", what, name, state) != 3)
		return;
	bool yes = spa_streq(state, "oui");
	for (int i = 0; i < card->model->n_routes && spa_streq(what, "port"); i++) {
		struct route *r = &card->model->routes[i];
		if (!spa_streq(r->name, name))
			continue;
		r->available = yes ? SPA_PARAM_AVAILABILITY_yes : SPA_PARAM_AVAILABILITY_no;
		if (!yes && card->routes[r->device] == i)
			card->routes[r->device] = best_route(card, r->device);
		emit_info(card, &card->hooks, ENUM_ROUTE | ROUTE);
	}
	for (int i = 0; i < card->model->n_profiles && spa_streq(what, "profil"); i++) {
		if (!spa_streq(card->model->profiles[i].name, name))
			continue;
		card->model->profiles[i].available = yes;
		emit_info(card, &card->hooks, ENUM_PROFILE);
	}
}

static void on_signal(void *data, int number)
{
	(void)number;
	pw_main_loop_quit(((struct card *)data)->loop);
}

int main(int argc, char *argv[])
{
	struct card card = { .id = SPA_ID_INVALID, .routes = { -1, -1, -1 } };

	pw_init(NULL, NULL);
	setvbuf(stdout, NULL, _IOLBF, 0);
	setvbuf(stdin, NULL, _IONBF, 0);
	if (argc != 2 || (!spa_streq(argv[1], "interne") && !spa_streq(argv[1], "casque"))) {
		fprintf(stderr, "usage : carte interne|casque\n");
		return 2;
	}
	card.model = &models[spa_streq(argv[1], "casque")];
	card.params[0] = SPA_PARAM_INFO(SPA_PARAM_EnumProfile, SPA_PARAM_INFO_READ);
	card.params[1] = SPA_PARAM_INFO(SPA_PARAM_Profile, SPA_PARAM_INFO_READWRITE);
	card.params[2] = SPA_PARAM_INFO(SPA_PARAM_EnumRoute, SPA_PARAM_INFO_READ);
	card.params[3] = SPA_PARAM_INFO(SPA_PARAM_Route, SPA_PARAM_INFO_READWRITE);
	spa_hook_list_init(&card.hooks);
	card.device.iface = SPA_INTERFACE_INIT(SPA_TYPE_INTERFACE_Device, SPA_VERSION_DEVICE, &device_methods, &card);

	card.loop = pw_main_loop_new(NULL);
	struct pw_loop *loop = pw_main_loop_get_loop(card.loop);
	pw_loop_add_signal(loop, SIGINT, on_signal, &card);
	pw_loop_add_signal(loop, SIGTERM, on_signal, &card);
	pw_loop_add_io(loop, 0, SPA_IO_IN | SPA_IO_HUP, false, on_input, &card);
	struct pw_context *context = pw_context_new(loop, NULL, 0);
	card.core = pw_context_connect(context, NULL, 0);
	if (card.core == NULL) {
		fprintf(stderr, "PipeWire ne répond pas\n");
		return 1;
	}
	pw_core_add_listener(card.core, &card.core_listener, &core_events, &card);
	card.exported = pw_core_export(card.core, SPA_TYPE_INTERFACE_Device, NULL, &card.device, 0);
	pw_proxy_add_listener(card.exported, &card.exported_listener, &exported_events, &card);
	pw_main_loop_run(card.loop);
	pw_context_destroy(context);
	pw_main_loop_destroy(card.loop);
	return 0;
}
