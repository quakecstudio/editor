// SPDX-License-Identifier: GPL-3.0-or-later
// The builtins that read JSON.
void(float n) line = { print(ftos(n), "\n"); };
void(string s) quoted = { print("[", s, "]"); };

void(jsonnode node, float depth) shown =
{
	local int i;
	local jsonnode child;
	local float n;
	for (n = 0; n < depth; n++) print("..");
	print(itos(json_get_value_type(node)), " "); quoted(json_get_name(node)); print(" ", itos(json_get_integer(node)), " ");
	print(ftos(json_get_float(node)), " "); quoted(json_get_string(node)); print(" ", itos(json_get_length(node)), "\n");
	for (i = 0; i < json_get_length(node); i++)
	{
		child = json_get_child_at_index(node, i);
		shown(child, depth + 1);
	}
};

void(string text) read =
{
	local jsonnode root = json_parse(text);
	if (!root)
	{
		print("none\n");
		return;
	}
	shown(root, 0);
	json_free(root);
};

void() test =
{
	local jsonnode root;
	// spec FTEBI-17.1: what a text may have
	read("{\"name\": \"value\", \"n\": -12.5, \"list\": [1, 2.5, \"x\", [], {}], \"t\": true, \"f\": FALSE, \"z\": Null}");
	read(" \t\r\n[ 1,2, 3 ] // the end\n"); read("/* a */ { /* b */ \"k\" /* c */ : /* d */ 1 /* e */ , \"l\" : 2 }");
	read(""); read("  "); read("[1 ,2]"); read("[1,2,]"); read("[,]"); read("{\"a\":1,}"); read("{\"a\" 1}"); read("{\"a\"}");
	read("{\"a\", \"b\":2}"); read("{a:1}"); read("[1] 2"); read("[1"); read("{\"a\":1"); read("\"open"); read("{\"a\":}"); read("[}");
	read("word"); read("-3e2"); read("0x10"); read("TRUE"); read("5"); read("\"5.75\""); read("\"\""); read("{\"\":1}");
	read("{\"a\":1,\"a\":2}"); read("[1:2]"); read("[[1,[2]],3]"); read("\xef\xbb\xbf[7]"); read("[\"a\"\"b\"]"); read("/* open"); read("1 /* open");
	// spec FTEBI-17.2: the text of a string
	read("\"q\\\"s\\\\ \\/ \\x\""); read("\"tab\\tend\\n\""); read("\"\\q\\\\\"");
	// spec FTEBI-17.3: values by name and by place
	root = json_parse("{\"one\": 1, \"two\": {\"three\": 3}, \"list\": [4, 5]}");
	line(json_get_float(json_find_object_child(root, "one")));
	line(json_get_float(json_find_object_child(json_find_object_child(root, "two"), "three")));
	line(json_get_float(json_find_object_child(json_find_object_child(root, "list"), "1")));
	line(json_find_object_child(root, "One") ? 1 : 0); line(json_find_object_child(root, "") ? 1 : 0);
	line(json_find_object_child(json_find_object_child(root, "one"), "one") ? 1 : 0);
	line(json_get_child_at_index(root, 3i) ? 1 : 0); line(json_get_child_at_index(root, -1i) ? 1 : 0);
	line(json_get_child_at_index(json_get_child_at_index(root, 0i), 0i) ? 1 : 0);
	json_free(root);
	root = __NULL__; shown(root, 0); line(json_find_object_child(root, "x") ? 1 : 0);
};
