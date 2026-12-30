// SPDX-License-Identifier: GPL-3.0-or-later
// The clients' slots, their info strings and the server's work. The clients are bots of the program's.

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

void() watches =
{
	// spec FTEBI-33.1: a client each tenth of a second
	entity was = self; self = spawn(); setorigin(self, '200 200 40');
	sleep(0.2);
	entity a = checkclient(), b = checkclient();
	line(a == b);
	two.flags |= 128;
	sleep(0.2); place(checkclient());
	sleep(0.2); place(checkclient());
	two.flags = 0; one.flags = 128;
	sleep(0.2); place(checkclient());
	sleep(0.2); place(checkclient());
	two.health = 0;
	place(checkclient());
	two.health = 100; one.flags = 0;
	remove(self); self = was;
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
	setorigin(two, '300 100 64');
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
	// spec FTEBI-34.2, FTEBI-34.3: any bytes, of any length
	int *store = memalloc(64);
	store[0] = 0x00410042; store[1] = 0x5c22000a;
	forceinfokeyblob(one, "raw", store, 8);
	whole(infokey_blob(one, "raw"));
	whole(infokey_blob(one, "raw", store + 4, 8)); line(store[4] == store[0]); line(store[5] == store[1]);
	store[4] = 0; whole(infokey_blob(one, "raw", store + 4, 2)); whole(store[4]);
	text(infokey(one, "raw"));
	setserverkey("raw", store, 8); whole(serverkeyblob("raw")); whole(serverkeyblob("raw", store + 8, 8));
	line(store[8] == store[0]);
	setlocalinfo("raw", store, 6); whole(getlocalinfo("raw"));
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
	// spec FTEBI-35.5: a server alone
	clusterevent("a", "b", "c", "d");
	text(clustertransfer(one)); text(clustertransfer(one, "there"));
	// spec FTEBI-35.1
	logfrag(one, two); logfrag(world, two);
	line(ex_finaleFinished());
};

void() broken =
{
	// spec FTEBI-31.1, FTEBI-31.2: an entity that is shown and freed
	entity e = spawn();
	e.gauge_ = 3; e._x = 4; e.note_y = "left out"; e.netname = "a thing"; e.view_ofs = '1 2 3';
	entity was = self; self = e;
	eprint(e);
	objerror("it is ", "broken");
	self = was;
	print("not reached\n");
};

void() test =
{
	bots(); watches(); aims(); infos(); blobs(); names(); switches(); works();
	// spec FTEBI-33.7
	parm1 = 5; setspawnparms(one); line(parm1);
	// spec FTEBI-33.4: a bot leaves its slot
	dropclient(two); dropclient(world);
	sleep(0.3); line(clienttype(two));
};
