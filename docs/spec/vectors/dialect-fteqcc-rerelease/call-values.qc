// SPDX-License-Identifier: GPL-3.0-or-later
//
// Two calls in one expression for each type a function returns. The first call's value is copied
// out of the return global before the second call overwrites it (FTE-18.5).
//
// `cargo xtask compiler-diff --fast` compiles the program with FTEQCC and with qc-codegen, which
// write the same statements. The test `call_values` of qs-tests runs it: it sets `one_*` and
// `two_*`, calls `args_*`, `kept_*` and `step_*`, and reads `first_*` and `second_*`. It also
// calls `step_made` and reads `placed`. Both also compile it with the `#pragma target` line
// naming `id`.

#pragma target fte_5768

typedef struct { float a; float b; } two_t;
typedef struct { float a; float b; float c; } three_t;
typedef union { float a; vector v; } either_t;
typedef .float field_t;
typedef float *pointer_t;
typedef float() function_t;
enum big_t : __int64 { BIG = 5 };
accessor word_t : float { };
accessor place_t : vector { };
accessor wide_t : __double { };

// `args_`: both values are arguments. `kept_`: the first argument is an assignment's value, which
// is still the call's. `dropped_`: the assignment's value is discarded, and a call follows.
// `step_`: both calls are in the step of a `for`, whose statements follow the loop's body.
#define CALLS(NAME, TYPE) \
	var TYPE one_##NAME, two_##NAME, first_##NAME, second_##NAME, stored_##NAME; \
	TYPE() make_one_##NAME = { return one_##NAME; }; \
	TYPE() make_two_##NAME = { return two_##NAME; }; \
	void(TYPE a, TYPE b) take_##NAME = { first_##NAME = a; second_##NAME = b; }; \
	void() args_##NAME = { take_##NAME(make_one_##NAME(), make_two_##NAME()); }; \
	void() kept_##NAME = { take_##NAME(stored_##NAME = make_one_##NAME(), make_two_##NAME()); }; \
	void() dropped_##NAME = { stored_##NAME = make_one_##NAME(); make_two_##NAME(); }; \
	void() step_##NAME = \
	{ \
		local float turn; \
		for (turn = 0; turn < 1; take_##NAME(make_one_##NAME(), make_two_##NAME())) \
			turn = turn + 1; \
	};

// A vector made in a step.
float passed;
vector placed;
void(vector at) keep_made = { placed = at; };
void() step_made =
{
	for (passed = 0; passed < 2; keep_made([passed, passed + 1, 7]))
		passed = passed + 1;
};

CALLS(float, float)
CALLS(vector, vector)
CALLS(string, string)
CALLS(entity, entity)
CALLS(field, field_t)
CALLS(function, function_t)
CALLS(pointer, pointer_t)
CALLS(int, int)
CALLS(uint, __uint32)
CALLS(int64, __int64)
CALLS(uint64, __uint64)
CALLS(double, __double)
CALLS(variant, variant)
CALLS(two, two_t)
CALLS(three, three_t)
CALLS(either, either_t)
CALLS(enum, big_t)
CALLS(word, word_t)
CALLS(place, place_t)
CALLS(wide, wide_t)
