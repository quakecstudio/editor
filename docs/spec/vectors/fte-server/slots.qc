// SPDX-License-Identifier: GPL-3.0-or-later
// The clients' slots, their info strings and the server's work. The clients are bots of the program's.

// Each builtin is found by its name (FTEBI-1.4).
vector(entity e, float speed) aim = #0;
entity() checkclient = #0;
float(entity client) clienttype = #0;
void(string dest, string from, string cmd, string info) clusterevent = #0;
string(entity player, ...) clustertransfer = #0;
void(string name, string value) cvar_set = #0;
void(entity client) dropclient = #0;
entity(float entnum) edict_num = #0;
float(entity player) ex_CheckPlayerEXFlags = #0;
float() ex_finaleFinished = #0;
float(entity player, string key, string value) forceinfokey = #0;
float(entity player, string key, void *data, int size) forceinfokeyblob = #0;
string(float) ftos = #0;
int(string key, ...) getlocalinfo = #0;
string(entity e, string key) infokey = #0;
int(entity e, string key, ...) infokey_blob = #0;
float(entity e, string key) infokeyf = #0;
void(entity killer, entity killee) logfrag = #0;
void(vector angles) makevectors = #0;
entity(string match, ...) matchclientname = #0;
void*(int size) memalloc = #0;
void(void *ptr) memfree = #0;
float(entity ent) num_for_edict = #0;
string(string s) precache_sound = #0;
void(string text, ...) print = #0;
void(entity e) remove = #0;
float(float resourcetype, float tryload, string resourcename) resourcestatus = #0;
string(string key) serverkey = #0;
int(string key, ...) serverkeyblob = #0;
float(string key, ...) serverkeyfloat = #0;
void(entity ent, float colours) setcolor = #0;
void(string key, ...) setlocalinfo = #0;
void(entity e, vector o) setorigin = #0;
void(string key, ...) setserverkey = #0;
void(entity e, vector min, vector max) setsize = #0;
void(entity e) setspawnparms = #0;
entity() spawn = #0;
entity() spawnclient = #0;
float(string) stof = #0;
float(string s, float at) str2chr = #0;
string(string s, ...) strcat = #0;
float(string s) strlen = #0;
string(vector) vtos = #0;

.float takedamage, health, team, flags, weapon;
.vector view_ofs, v_angle;
.string netname;
.float gauge_;
.float _x;
.string note_y;
vector v_forward, v_right, v_up;
float parm1;

void(float n) line = { print(ftos(n), "\n"); };
void(int n) whole = { print(ftos((float)n), "\n"); };
void(string s) text = { print("[", s, "]\n"); };
void(entity e) place = { line(num_for_edict(e)); };

// The number of an entity, which `matchclient` gives in the place of the entity.
float(string name) matches = { entity e = matchclientname(name); return (float)*(int*)&e; };
float(string name, float which) matches2 = { entity e = matchclientname(name, which); return (float)*(int*)&e; };

entity one, two;

void() bots =
{
	// spec FTEBI-33.5, FTEBI-33.6: a slot without a client, and with a bot
	line(clienttype(edict_num(1)));
	one = spawnclient();
	two = spawnclient();
	place(one); place(two);
	line(clienttype(one)); line(clienttype(two)); line(clienttype(world));
	entity e = spawn(); line(clienttype(e)); remove(e);
	setorigin(one, '100 100 24'); setorigin(two, '300 100 24');
	setsize(one, '-16 -16 -24', '16 16 32'); setsize(two, '-16 -16 -24', '16 16 32');
	one.health = two.health = 100;
	one.view_ofs = two.view_ofs = '0 0 22';
	one.solid = two.solid = 3;
	one.takedamage = two.takedamage = 2;
	setorigin(one, one.origin); setorigin(two, two.origin);
};

entity watcher;

// Who the watcher may see now.
void() watches =
{
	entity was = self; self = watcher;
	place(checkclient());
	self = was;
};

void() aims =
{
	// spec FTEBI-33.2, FTEBI-33.3: at an enemy near the way of the shot
	vector v;
	cvar_set("sv_aim", "0.93");
	forceinfokey(one, "aim", "0.5");
	makevectors('0 0 0'); v = aim(one, 1000); print(vtos(v), "\n");
	makevectors('0 15 0'); v = aim(one, 1000); print(vtos(v), "\n");
	makevectors('0 60 0'); v = aim(one, 1000); print(vtos(v), "\n");
	setorigin(two, '300 100 90');
	makevectors('0 0 0'); v = aim(one, 1000); print(vtos(v), "\n");
	forceinfokey(one, "noaim", "1"); v = aim(one, 1000); print(vtos(v), "\n");
	forceinfokey(one, "noaim", ""); v = aim(one, 1000); print(vtos(v), "\n");
	forceinfokey(one, "aim", "1"); v = aim(one, 1000); print(vtos(v), "\n");
	forceinfokey(one, "aim", "20"); v = aim(one, 1000); print(vtos(v), "\n");
	cvar_set("teamplay", "1"); one.team = two.team = 3; v = aim(one, 1000); print(vtos(v), "\n");
	two.team = 4; v = aim(one, 1000); print(vtos(v), "\n");
	cvar_set("teamplay", "0");
	setorigin(two, '300 100 24');
};

void() infos =
{
	// spec FTEBI-34.1, FTEBI-34.5: a bot's keys
	text(infokey(one, "ip")); text(infokey(one, "realip"));
	text(infokey(one, "protocol")); text(infokey(one, "ping")); text(infokey(one, "svping"));
	text(infokey(one, "download")); text(infokey(one, "csqcactive")); text(infokey(one, "challenge"));
	text(infokey(one, "guid")); text(infokey(one, "*VIP")); text(infokey(one, "*cert_sha1"));
	text(infokey(one, "nothing"));
	line(stof(infokey(two, "*userid")) - stof(infokey(one, "*userid")));
	forceinfokey(one, "mine", "a value"); text(infokey(one, "mine"));
	forceinfokey(one, "*star", "1.5"); line(infokeyf(one, "*star"));
	forceinfokey(one, "mine", ""); text(infokey(one, "mine"));
	entity e = spawn(); text(infokey(e, "mine")); forceinfokey(e, "mine", "x"); remove(e);
	// spec FTEBI-34.1, FTEBI-34.4: the server's and the local ones
	text(infokey(world, "modelname"));
	setserverkey("shared", "public"); text(infokey(world, "shared")); text(serverkey("shared"));
	setlocalinfo("hidden", "private"); text(infokey(world, "hidden")); text(serverkey("hidden"));
	setlocalinfo("shared", "other"); text(infokey(world, "shared"));
	setserverkey("shared", ""); text(infokey(world, "shared"));
	setserverkey("number", "2.5"); line(serverkeyfloat("number")); line(serverkeyfloat("none", 7)); line(serverkeyfloat("none"));
};

void() blobs =
{
	// spec FTEBI-34.2, FTEBI-34.3: any bytes, of any length. A size after `...` is written as an int.
	int *store = memalloc(64);
	store[0] = 0x00410042; store[1] = 0x5c22000a;
	forceinfokeyblob(one, "raw", store, 8);
	whole(infokey_blob(one, "raw"));
	whole(infokey_blob(one, "raw", store + 4, 8i)); line(store[4] == store[0]); line(store[5] == store[1]);
	store[4] = 0; whole(infokey_blob(one, "raw", store + 4, 2i)); whole(store[4]);
	text(infokey(one, "raw"));
	setserverkey("raw", store, 8i); whole(serverkeyblob("raw")); whole(serverkeyblob("raw", store + 8, 8i));
	line(store[8] == store[0]);
	setlocalinfo("raw", store, 6i); whole(getlocalinfo("raw"));
	whole(getlocalinfo("none"));
	memfree(store);
	string long = "0123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789";
	forceinfokey(one, "long", strcat(long, long, long, long, long, long));
	line(strlen(infokey(one, "long")));
};

void() names =
{
	// spec FTEBI-34.6: what the server reads
	forceinfokey(one, "name", "Ranger"); text(one.netname); text(infokey(one, "name"));
	forceinfokey(two, "name", "Ranger"); text(two.netname);
	forceinfokey(two, "name", "  Grunt:\"x  "); text(two.netname); text(infokey(two, "name"));
	// spec FTEBI-34.7: both colours, and the team
	setcolor(one, 0x4d); line(one.team); text(infokey(one, "topcolor")); text(infokey(one, "bottomcolor"));
	text(infokey(one, "team"));
	setcolor(one, 0xff); line(one.team); text(infokey(one, "topcolor")); text(infokey(one, "team"));
	setcolor(world, 3);
	forceinfokey(one, "bottomcolor", "4"); text(infokey(one, "team")); line(one.team);
	// spec FTEBI-34.8: who has a name
	line(matches("rang")); line(matches("r")); line(matches("nobody")); line(matches("*"));
	line(matches2("r", 0)); line(matches2("r", 1)); line(matches2("r", 2)); line(matches2("*", 1));
	line(matches(infokey(two, "*userid")));
};

// The characters of the name that the server takes, its marks among them.
void(string name) marked =
{
	forceinfokey(one, "name", name);
	string codes = "";
	for (float i = 0; i < strlen(one.netname); i++)
		codes = strcat(codes, " ", ftos(str2chr(one.netname, i)));
	text(codes);
};

void() marks =
{
	// spec FTEBI-34.11: a name keeps its colours
	marked("^1Red^7 Ranger"); marked("^1All red"); marked("^0a^1b^2c^3d^4e^5f^6g^7h^8i^9j");
	marked("^xf80rich"); marked("^xf80ri^xf80ch^7!"); marked("^&4fback^&--none"); marked("^&f4x"); marked("^&-1y");
	marked("^hhalf^h"); marked("^bblink^b"); marked("^aother^a"); marked("^h^bboth"); marked("^d^1gone");
	marked("^^1caret"); marked("  blank  "); marked("a:b:c"); marked("^[link^]"); marked("^{e010}"); marked("^{41}bc");
	marked("^mbold^m"); marked("^s^1a^rb"); marked("\x12\x13gold"); marked("\xe1bc"); marked("\xe1\xe2c");
	marked("^1\xe1^2b"); marked("\x01start"); marked("\x8d\x8a\x1c"); marked("0123456789012345678901234567890123456789012345");
	marked("^1a^2b^3c^4d^5e^6f^1a^2b^3c^4d^5e^6f^1a^2b^3c^4d^5e^6f");
	marked("^"); marked("^7"); marked("^1"); marked("a^"); marked("a;b"); marked("a$b"); marked("&cf80amp&r");
	// A text colour and one behind it, and what each mark leaves of the last.
	marked("^&4Fback^&--none"); marked("^&F4x"); marked("^3^&4-x"); marked("^&4C^&4-x"); marked("^b^h^&4-x");
	marked("^xf80r^&4-x"); marked("^b^xf80r^1x"); marked("^&4C^xf80r^7x"); marked("^x000r"); marked("^a\xe1z");
	marked("^bb^bc"); marked("^aa^ac"); marked("^hh^hc"); marked("^a\x10^ab"); marked("^s^1^s^2^s^3^s^s^5a^r^r^r^rb");
	marked("^a^`u8:\x01x`=y"); marked("^`u8:\x01x`=y"); marked("^b&cf80a&rb"); marked("a^]b"); marked("^{20}");
	marked("^&4C^hq^[ab"); marked("^xf80q^[ab"); marked("^&4Cq^[ab"); marked("^bq^[ab");
	cvar_set("dpcompat_console", "1"); marked("\x03x"); cvar_set("dpcompat_console", "0"); marked("\x03x");
	cvar_set("sv_highchars", "0"); marked("\xe1bc"); marked("^aother"); marked("plain");
	cvar_set("sv_highchars", "1"); cvar_set("com_parseutf8", "1");
	marked("\xe1bc"); marked("^aother"); marked("\xc3\xa9t\xc3\xa9"); marked("^1\xc3\xa9"); marked("^{e1c1}x");
	cvar_set("com_parseutf8", "0");
	marked("Ranger");
};

void() switches =
{
	// spec FTEBI-34.9: when a weapon is changed
	line(ex_CheckPlayerEXFlags(one));
	forceinfokey(one, "w_switch", "1"); line(ex_CheckPlayerEXFlags(one));
	forceinfokey(one, "w_switch", "8"); line(ex_CheckPlayerEXFlags(one));
	forceinfokey(one, "w_switch", ""); forceinfokey(one, "b_switch", "1"); line(ex_CheckPlayerEXFlags(one));
	line(ex_CheckPlayerEXFlags(world));
};

void() works =
{
	// spec FTEBI-35.3: what has been loaded
	line(resourcestatus(0, 0, "none")); line(resourcestatus(1, 0, "none.wav"));
	precache_sound("misc/some.wav"); line(resourcestatus(1, 0, "misc/some.wav"));
	line(resourcestatus(2, 0, "none")); line(resourcestatus(9, 0, "none"));
	// spec FTEBI-35.5: a server alone. FTE has transfers only in its builds for Linux and Windows, so none is asked.
	clusterevent("a", "b", "c", "d");
	text(clustertransfer(one));
	// spec FTEBI-35.1
	logfrag(one, two); logfrag(world, two);
	line(ex_finaleFinished());
};

float steps, wakes;

// Each step is long enough after the last one that `checkclient` chooses again.
void() next_step =
{
	if (time < wakes)
		return;
	wakes = time + 0.2;
	steps += 1;
	// spec FTEBI-33.1: a client each tenth of a second
	if (steps == 1) { watches(); watches(); two.flags |= 128; }
	else if (steps == 2) watches();
	else if (steps == 3) { watches(); two.flags = 0; one.flags = 128; }
	else if (steps == 4) watches();
	else if (steps == 5) { watches(); two.health = 0; watches(); two.health = 100; one.flags = 0; }
	else if (steps == 6) { watches(); setorigin(watcher, '200 3000 40'); watches(); setorigin(watcher, '200 200 40'); }
	// spec FTEBI-33.4: a bot leaves its slot
	else if (steps == 7) { remove(watcher); cvar_set("developer", "0"); dropclient(two); dropclient(world); }
	else { line(clienttype(two)); cvar_set("developer", "1"); test_frames = 0; }
};

void() test =
{
	cvar_set("developer", "0");
	bots(); aims(); infos(); blobs(); names(); marks(); switches(); works();
	// spec FTEBI-33.7
	parm1 = 5; setspawnparms(one); line(parm1);
	watcher = spawn(); setorigin(watcher, '200 200 40');
	wakes = time + 0.2;
	test_frame = next_step; test_frames = 1;
};
