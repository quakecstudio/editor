# FTE's virtual machine

Prefix: `FTEVM` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes how FTEQW runs a program: its opcodes 66 to 281, the memory a pointer can reach, and what
it does differently from id's virtual machine for opcodes 0 to 65. It is as implemented by
`engine/qclib/` in [fte-team/fteqw](https://github.com/fte-team/fteqw) at commit
`f937b9d88f71fc4429db5fe56c6a98d922711b2e`. Implemented by `qc-vm` (`src/fte.rs` and `src/fte/`)
and `qc-edict` (`src/fte_memory.rs`).

id's virtual machine is in [`vm.md`](vm.md). The opcodes' numbers and names are FTEQCC's table
([`dialect-fteqcc.md`](dialect-fteqcc.md), FTEF-23.1).

Notation:

- `a`, `b` and `c` are a statement's operands. "The float in a" is the float in the global slot that
  operand a names.
- A whole number is a signed 32-bit number unless the text says otherwise. A long is a 64-bit whole
  number, and a double is a 64-bit float.
- `%i`, `%x`, `%u` and `%s` in a message are C's `printf` conversions. `%x` is lower-case
  hexadecimal without `0x`, and `%#x` has the `0x`.

**Reference build.** Where the C is undefined or depends on the CPU, the statements fix the answer of
an x86-64 build. The FTE oracle is built with `-fno-strict-aliasing`, `-ffp-contract=off` and
`-fsigned-char` ([`oracles/README.md`](../../oracles/README.md)).

## FTEVM-1 When it applies

**Source:** this project.

- **FTEVM-1.1** A program runs on FTE's virtual machine when the host asks for FTE's opcodes. The
  host asks for them when the project's engine is FTEQW. Every other engine runs its game's own
  opcodes, and an opcode of FTE's then stops the program with `Bad opcode` (VM-19.5).

## FTEVM-2 Memory

**Source:** `initlib.c`, `PRAddressableExtend`, `PR_memalloc`, `PR_InitEnts`, `PR_Configure`;
`pr_edict.c`, `PR_ReallyLoadProgs`, `ED_AllocIndex`; `progsint.h`, `LOCALSTACK_SIZE`.

A pointer is a byte address in one block of memory. The block holds, in order, the strings, the
globals, the local stack, the world's fields, and the fields of each other entity.

- **FTEVM-2.1** The string table starts at address 0, so a string value of the program is the
  address of its text. The table is rounded up to a multiple of 4 bytes, with at least one byte of 0
  after its last byte. A program may write to it.
- **FTEVM-2.2** Global slot 0 follows the string table. After the last global come 12 bytes of 0.
- **FTEVM-2.3** The local stack follows the globals. It is `FTEVM_LOCALSTACK_SIZE` slots, and 4 bytes
  follow it.
- **FTEVM-2.4** The world's fields follow the local stack, and 4 bytes follow them. Then each entity
  has a block, in the order of their numbers from 1. A block is these, in order:
  - 8 bytes that belong to FTE's allocator;
  - the entity's fields;
  - bytes that round the 8 and the fields up to a multiple of 64;
  - 4 bytes more.
- **FTEVM-2.5** The memory in use, `prinst.addressableused`, ends after the block of the last entity.
  A pointer to a later address is out of bounds.
- **FTEVM-2.6** No address is 0x80000000 or more. From there up a string value names a temporary
  string or a string of the engine's (FTEVM-5.1). A program too large to fit is refused.
- **FTEVM-2.7** An entity value is the entity's number: 0 for the world, 1 for the first entity. id's
  is an offset in bytes (PROGS-17.4).
- **FTEVM-2.8** The memory the program allocates (FTEVM-25) starts at address 0x40000000, and the entities end
  before it. It ends before 0x70000000. The programs that are added (FTEVM-24.2) are from there to 0x80000000. FTE puts an allocated block among the entities' blocks instead, wherever
  memory ends at the time. Which address a block has is all that differs.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `FTEVM_LOCALSTACK_SIZE` | 1048576 | `progsint.h`, `LOCALSTACK_SIZE` |
| `FTEVM_MAX_STACK_DEPTH` | 1024 | `progsint.h`, `MAX_STACK_DEPTH` |
| `FTEVM_RUNAWAY` | 100000000 | `pr_exec.c`, `runaway` in `PR_ExecuteCode` |
| `FTEVM_MAX_TEMP_STRING` | 1048576 | `initlib.c`, `1u<<20u` in `PR_GetWriteTempStringPtr` |

## FTEVM-3 Statements and operands

**Source:** `pr_edict.c`, `PR_CleanUpStatements16`, `PR_CleanUpStatements32`, `PR_ReallyLoadProgs`;
`execloop.h`, `safedefault`.

FTE changes the statements once, when it loads the program.

- **FTEVM-3.1** Opcodes 0 to 281 have the numbers and names of FTEQCC's table. Opcodes 66 to 281 are
  listed in [The opcodes](#the-opcodes).
- **FTEVM-3.2** `OP_UNUSED`, `OP_POP` and every number that is not in 0 to 281 stop the program with
  `Bad opcode %i`, the statement's opcode, when they are executed.
- **FTEVM-3.3** An operand that is a global slot must be less than the number of globals plus 3. The
  loader gives any other statement the opcode `~0`. So the message of FTEVM-3.2 has 65535 in a
  program with 16-bit statements and -1 in one with 32-bit statements. These operands are not global
  slots and may be any number:
  - a of `OP_GOTO`;
  - b of `OP_IF_*`, `OP_IFNOT_*` and `OP_CASE`;
  - c of `OP_CASERANGE`;
  - b and c of `OP_BOUNDCHECK`.
- **FTEVM-3.4** The jump of an `OP_SWITCH_*` is checked as FTEVM-3.3 checks a global slot, as an
  unsigned number. So a `switch` cannot jump back, nor as far forward as the number of globals plus 3.
- **FTEVM-3.5** A program's calls carry their arguments when either of these holds:
  - its format is uHexen2's;
  - operand b of some `OP_CALL1` to `OP_CALL8` in it is not 0.

  Then the loader makes every `OP_CALL1` to `OP_CALL8` the `OP_CALL1H` to `OP_CALL8H` with the same
  number of arguments.
- **FTEVM-3.6** In a program whose calls carry their arguments, an `OP_RAND0` to `OP_RANDV2` whose c is
  0 has 1, the return slot, instead.
- **FTEVM-3.7** A long or a double takes two slots. The low 32 bits are in the first.
- **FTEVM-3.8** The slots after the last global, which FTEVM-3.3 lets an operand name, are the zeros of
  FTEVM-2.2. An opcode may read and write them.
- **FTEVM-3.9** An opcode that writes a vector writes one component at a time, in order, and reads
  each component when it needs it. So where the operands overlap, a later component is made from a
  slot already written. A scalar operand of a vector opcode is read once, before the first component
  is written.

## FTEVM-4 Globals the loader changes

**Source:** `pr_edict.c`, `PR_ReallyLoadProgs`.

- **FTEVM-4.1** The value of a global defined as a pointer counts from global slot 0 when its bit 31 is
  set. The loader clears that bit and adds the address of global slot 0. A global with another type,
  or without the bit, keeps its value.
- **FTEVM-4.2** The loader stores 0 in the global `thisprogs`, the number of the server's program, and
  1.0 in the global `__ext__fasttrackarrays`. Each is stored only when the program defines it.

## FTEVM-5 String values

**Source:** `initlib.c`, `PR_StringToNative`; `pr_exec.c`, `PR_RunWarning`.

- **FTEVM-5.1** The top two bits of a string value say what it names:
  - 10 is a temporary string, whose number is in the other bits;
  - 11 is a string of the engine's, whose number is in the other bits;
  - 00 and 01 are the text at that address, up to its first byte of 0, wherever in memory it is.
- **FTEVM-5.2** A value that names no string is the empty string, and FTE warns of it with one of these
  lines:
  - `invalid temp string %x`;
  - `invalid static string %x`;
  - `invalid string offset %x`, for an address past the memory in use.

  A statement warns once. A second value of the same statement that names no string says nothing.

- **FTEVM-5.3** A string that the engine makes of a map key's text is a temporary string, so a pointer
  reads and writes its characters (FTEVM-11.3, FTEVM-12.4). A string made of a value set in the
  editor or carried over by a reload (WORLD-10.4) is one too.
- **FTEVM-5.4** `OP_EQ_S` and `OP_NE_S` read the text of b before the text of a, so when neither names a
  string the warning is of b. The C is
  `strcmp(PR_StringToNative(&progfuncs->funcs, OPA->string),PR_StringToNative(&progfuncs->funcs, OPB->string))`
  in `execloop.h`. C leaves the order of the two calls to the compiler, and gcc for x86-64 makes the
  second one first.

## FTEVM-6 Arithmetic

**Source:** `execloop.h`.

- **FTEVM-6.1** Floats add, subtract, multiply and divide as IEEE single precision does. A division by
  0 gives an infinity or a NaN and no message.
- **FTEVM-6.2** The vector opcodes are these:
  - `OP_ADD_V` and `OP_SUB_V` work component by component;
  - `OP_MUL_V` is the dot product, summed from the first component to the last;
  - `OP_MUL_FV`, `OP_MUL_VF`, `OP_MUL_IV` and `OP_MUL_VI` multiply each component by the number, as a
    float;
  - `OP_DIV_VF` divides each component by the float in b.
- **FTEVM-6.3** Whole numbers wrap when they add, subtract or multiply. `OP_DIV_I` drops the remainder.
  It gives 0 for a division by 0, and 2147483647 for -2147483648 divided by -1. `OP_SUB_S` subtracts
  as `OP_SUB_I` does.
- **FTEVM-6.4** `OP_DIV_U` divides unsigned numbers and gives 0 for a division by 0.
- **FTEVM-6.5** Between a whole number and a float, `OP_ADD_*`, `OP_SUB_*`, `OP_MUL_*` and `OP_DIV_*`
  first make the whole number a float and give a float.
- **FTEVM-6.6** `OP_ADD_SF` adds the float in b, as a whole number, to the string value in a.
- **FTEVM-6.7** `OP_BITAND_F` and `OP_BITOR_F` make both floats whole numbers and the result a float.
  `OP_BITAND_*`, `OP_BITOR_*` and `OP_BITXOR_I` on whole numbers give a whole number. Between a whole
  number and a float, the float becomes a whole number and the result is a whole number.
- **FTEVM-6.8** `OP_LSHIFT_I` and `OP_RSHIFT_I` shift a by b, and `OP_RSHIFT_I` keeps the sign.
  `OP_RSHIFT_U` fills with 0. Only the low 5 bits of b count, as on x86.
- **FTEVM-6.9** The low 8 bits of b are a width and the bits above them are a place, both in bits:
  - `OP_BITEXTEND_I` gives the field of that width at that place in a, with its sign;
  - `OP_BITEXTEND_U` gives it without a sign;
  - `OP_BITCOPY_I` stores the low bits of a in that field of c, and leaves the rest of c as it was.

## FTEVM-7 Longs, doubles and conversions

**Source:** `execloop.h`.

- **FTEVM-7.1** `OP_ADD_I64`, `OP_SUB_I64` and `OP_MUL_I64` wrap. `OP_DIV_I64` and `OP_DIV_U64` drop the
  remainder. The bitwise opcodes work on all 64 bits.
- **FTEVM-7.2** `OP_LSHIFT_I64I`, `OP_RSHIFT_I64I` and `OP_RSHIFT_U64I` shift the long in a by the whole
  number in b, whose low 6 bits count, as on x86. `OP_RSHIFT_I64I` keeps the sign.
- **FTEVM-7.3** Doubles add, subtract, multiply and divide as IEEE double precision does.
- **FTEVM-7.4** A conversion to a wider number is exact: `OP_CONV_II64` keeps the sign, `OP_CONV_UI64`
  reads a as unsigned, and `OP_CONV_FD` makes a float a double. `OP_CONV_I64I` keeps the low 32 bits. A
  conversion to a float or a double that cannot hold the number gives the nearest, and of two
  equally near the even one.
- **FTEVM-7.5** A float or a double becomes a whole number or a long by dropping its fraction. A NaN,
  an infinity or a number out of range gives the lowest number of that type, as on x86-64.
- **FTEVM-7.6** `OP_CONV_DU64` and `OP_CONV_FU64` give an unsigned long. A number below 2^63 converts as
  to a long, so a negative one wraps. A number from 2^63 up has 2^63 subtracted before it converts,
  and bit 63 of the result flipped after.
- **FTEVM-7.7** `OP_CONV_FU` gives an unsigned whole number: the low 32 bits of the float as a long.

## FTEVM-8 Comparisons and logic

**Source:** `execloop.h`, `EVAL_FLOATISTRUE`.

- **FTEVM-8.1** `OP_NOT_F`, `OP_AND_F`, `OP_OR_F`, `OP_IF_F` and `OP_IFNOT_F` take a float as true when
  any of its bits but the sign is set. So -0 is false and a denormal number is true.
- **FTEVM-8.2** The comparisons of two floats, vectors, strings, entities or functions, and `OP_NOT_F`,
  `OP_NOT_V`, `OP_NOT_S`, `OP_NOT_ENT`, `OP_NOT_FNC`, `OP_AND_F` and `OP_OR_F`, write the float 1.0 or
  0.0.
- **FTEVM-8.3** Every other comparison, and `OP_NOT_I`, `OP_AND_*` and `OP_OR_*` with a whole number,
  write the whole number 1 or 0. `OP_LE_U`, `OP_LT_U`, `OP_LE_U64` and `OP_LT_U64` compare unsigned
  numbers. In `OP_AND_IF`, `OP_AND_FI`, `OP_OR_IF` and `OP_OR_FI` a float is true when it is not 0.
- **FTEVM-8.4** Floats and doubles compare exactly. A NaN is not equal to itself, and 0 equals -0. A
  whole number compared with a float becomes a float first, so 16777217 equals 16777216.0.
- **FTEVM-8.5** `OP_NOT_FNC` looks only at the low 24 bits of a function value. `OP_NOT_ENT`, `OP_EQ_E`
  and `OP_NE_E` compare the whole value with 0 or with each other.
- **FTEVM-8.6** `OP_NOT_S` is true for value 0 and for an empty string.
- **FTEVM-8.7** `OP_EQ_S` is true for equal values, for the same text, and for value 0 and an empty
  string. `OP_NE_S` writes 0.0 where `OP_EQ_S` is true. Otherwise it writes 1.0 when one value is 0, and
  else the difference between the first two bytes that differ, a's less b's.

## FTEVM-9 Stores to globals

**Source:** `execloop.h`.

- **FTEVM-9.1** `OP_STORE_*` copies a to b: one slot, two for `OP_STORE_I64` and three for `OP_STORE_V`.
- **FTEVM-9.2** `OP_STORE_IF` stores the whole number in a as a float, and `OP_STORE_FI` the float in a
  as a whole number.
- **FTEVM-9.3** `OP_MULSTORE_*`, `OP_DIVSTORE_F`, `OP_ADDSTORE_*` and `OP_SUBSTORE_*` change b by a.
  `OP_BITSETSTORE_F` sets the bits of a in b and `OP_BITCLRSTORE_F` clears them, both as whole numbers.
  None of them writes c.

## FTEVM-10 Entity fields

**Source:** `execloop.h`, `OP_LOAD_*`, `OP_STOREF_*`, `OP_ADDRESS`; `pr_exec.c`, `PR_ExecRunWarning`.

- **FTEVM-10.1** The entity in a must be one there is: less than the number of entities as an unsigned
  number. Otherwise the opcode warns and the program carries on.
- **FTEVM-10.2** `OP_LOAD_*` copies the field whose number is in b to c: one slot, two for `OP_LOAD_I64`
  and three for `OP_LOAD_V`. When it cannot, it does one of these:
  - for no such entity, it warns `OP_LOAD references invalid entity %i in %s` and writes 0 to one slot.
    `OP_LOAD_I64` and `OP_LOAD_V` say `OP_LOAD_V` in the message and write 0 to three slots;
  - for a field that does not fit in the entity, it warns `OP_LOAD references invalid field %i in %s`
    and writes 0 to one slot.
- **FTEVM-10.3** `OP_STOREF_*` stores c in the field whose number is in b. For no such entity it warns
  `OP_STOREF_? references invalid entity in %s`. For a field past the entity's last slot it warns
  `OP_STOREF_? references invalid field %i in %s`. Neither stores anything.
- **FTEVM-10.4** The world is read-only once the map is loaded, and so is an entity that the program
  protects (FTEBI-15.8). `OP_STOREF_*` and `OP_ADDRESS` then warn
  `assignment to read-only entity %i in %s (%s.%s)`, whose last two are the names of the global a and
  of the field, or `??` for one without a name. They check the entity first, then this, and then the
  field.
- **FTEVM-10.5** `OP_ADDRESS` writes the address of the field to c. For no such entity it warns
  `OP_ADDRESS references invalid entity in %s` and leaves c as it was. For a read-only entity it writes
  -1. It does not check the field.

## FTEVM-11 Loads through a pointer

**Source:** `execloop.h`, `QCPOINTERREADFAIL`; `initlib.c`, `PR_GetReadTempStringPtr`.

- **FTEVM-11.1** A load of n bytes is in bounds when its address, as an unsigned number, is less than
  the memory in use less n. So address 0 can be read, and the last n bytes in use cannot.
- **FTEVM-11.2** The address is a plus b times the size of what is loaded:
  - 4 bytes for `OP_LOADP_I`, `OP_LOADP_F`, `OP_LOADP_S`, `OP_LOADP_ENT`, `OP_LOADP_FLD`,
    `OP_LOADP_FNC`, `OP_LOADP_I64` and `OP_LOADP_V`, whatever they load;
  - 2 bytes for `OP_LOADP_U16` and `OP_LOADP_I16`;
  - 1 byte for `OP_LOADP_U8`, `OP_LOADP_I8` and `OP_LOADP_C`, whose b is a float.

  Every load of less than a slot gives a whole number, except `OP_LOADP_C`, which gives an unsigned byte
  as a float.
- **FTEVM-11.3** When a is a temporary string and the address is out of bounds, b counts from the start of
  the string's text. A load that does not fit in the bytes the string has gives 0.
- **FTEVM-11.4** A load of a slot or more that is out of bounds stops the program with
  `bad pointer read in %s (from %#x)`, the address.
- **FTEVM-11.5** A load of a byte or two that is out of bounds stops the program with
  `bad pointer read in %s (%i bytes into (null))`, the address.
- **FTEVM-11.6** `OP_LOADP_ITOF` and `OP_LOADP_FTOI` convert the slot at the address in a, and use neither b
  nor a temporary string. They check one byte and stop the program with
  `bad pointer read in %s (%#x)`.
- **FTEVM-11.7** A load of address -1 gives 0 and does not stop the program, except for the two opcodes of
  FTEVM-11.6. It is the address `OP_ADDRESS` gives for a read-only entity.

## FTEVM-12 Stores through a pointer

**Source:** `execloop.h`, `QCPOINTERWRITEFAIL`; `initlib.c`, `PR_GetWriteTempStringPtr`.

- **FTEVM-12.1** A store of n bytes is in bounds when its address less 1, as an unsigned number, is less
  than the memory in use less 1 and less n. So address 0 cannot be written.
- **FTEVM-12.2** The address is b plus c times the size of what is stored, with the sizes of FTEVM-11.2:
  4 bytes for a slot or more, 2 for `OP_STOREP_I16`, and 1 for `OP_STOREP_I8` and `OP_STOREP_C`. A store of
  less than a slot stores the low bytes of the whole number. `OP_STOREP_C` first makes the float in a a
  whole number.
- **FTEVM-12.3** A store to address -1 stores nothing and does not stop the program.
- **FTEVM-12.4** When b is a temporary string and the address is out of bounds, c counts from the start of
  the string's text. A store that ends at the string's last byte or after it first makes the string long
  enough. The new size is a multiple of 4, and the new bytes are 0. A string never grows past
  `FTEVM_MAX_TEMP_STRING` bytes.
- **FTEVM-12.5** A store that is out of bounds stops the program with
  `bad pointer write in %s (%x >= %x)`: the address and the memory in use. At address 0 the message is
  `bad pointer write in %s (null pointer)`, but only for a store of one slot or two.
- **FTEVM-12.6** `OP_STOREP_IF` stores a whole number as a float and `OP_STOREP_FI` a float as a whole
  number. Out of bounds they stop the program with `bad pointer write in %s`.
- **FTEVM-12.7** `OP_MULSTOREP_*`, `OP_DIVSTOREP_F`, `OP_ADDSTOREP_*`, `OP_SUBSTOREP_*`, `OP_BITSETSTOREP_F`
  and `OP_BITCLRSTOREP_F` change what the pointer in b names, by a. All but the last two write the result
  to c too. They change no temporary string, and stop the program at address 0 and -1 with the first
  message of FTEVM-12.5.

## FTEVM-13 Arrays, globals by number and pushed memory

**Source:** `execloop.h`; `pr_edict.c`, `PR_GlobalStringNoContents`.

- **FTEVM-13.1** `OP_GLOBALADDRESS` writes the address of the global that is b, a whole number, slots past
  operand a.
- **FTEVM-13.2** `OP_ADD_PIW` adds 4 times the whole number in b to the pointer in a.
- **FTEVM-13.3** `OP_LOADA_*` copies the global that is b slots past operand a. An element that is not wholly
  one of the program's globals stops the program with `bad array read in %s (index %i)`.
- **FTEVM-13.4** `OP_GLOAD_*` copies the global whose number is in a. One that is not wholly one of the
  program's globals stops the program with `bad indexed global read in %s (%x >= %x)`: the number and the
  count of globals.
- **FTEVM-13.5** `OP_GSTOREP_*` stores a in the global whose number is in b, with the check of FTEVM-13.4 and
  `write` for `read` in its message.
- **FTEVM-13.6** `OP_FETCH_GBL_*` copies element b, a float made a whole number, of the array that starts at
  operand a. The slot before the array holds its last index. An element of `OP_FETCH_GBL_V` is three
  slots. An index above the last, as an unsigned number, stops the program with
  `array index out of bounds: %s[%d] (max %d)`: the global, the index and the last index.
  `OP_FETCH_GBL_V` leaves out the part in parentheses.
- **FTEVM-13.7** `OP_GADDRESS` stops the program with `OP_GADDRESS not implemented (found in %s)`.
- **FTEVM-13.8** `OP_BOUNDCHECK` stops the program unless the number in a is at least c and less than b,
  all unsigned. Operands b and c are the bounds themselves. The message is
  `Progs boundcheck failed. Value is %i. Must be %u<=value<%u`.
- **FTEVM-13.9** `OP_PUSH` writes the address of the next free slot of the local stack to c, and takes as
  many slots as the whole number in a. They are free again when the function returns. When the slots taken and
  those in use reach `FTEVM_LOCALSTACK_SIZE`, the program stops with
  `Progs pushed too much (%i bytes, %i parents, max %i)`.

## FTEVM-14 Jumps and switches

**Source:** `execloop.h`; `pr_exec.c`, `casecmp`, `casecmprange`.

- **FTEVM-14.1** A jump counts statements from the jump itself. The operand is signed.
- **FTEVM-14.2** `OP_IF_I` and `OP_IFNOT_I` test all the bits of a, so they take -0 as true. `OP_IF_F` and
  `OP_IFNOT_F` test a float as FTEVM-8.1 does.
- **FTEVM-14.3** `OP_IF_S` jumps when a is not 0, and `OP_IFNOT_S` when it is 0. They do not look at the text,
  so an empty string jumps as any other does. A value that names no string warns and counts as one.
- **FTEVM-14.4** `OP_SWITCH_*` notes operand a and how to compare it, and jumps by b. `OP_SWITCH_F` compares
  floats, `OP_SWITCH_V` vectors and `OP_SWITCH_S` strings. `OP_SWITCH_E`, `OP_SWITCH_FNC` and `OP_SWITCH_I`
  compare whole numbers. Each case reads the noted global again. A call or a return forgets the
  switch, and the cases then compare global 0 as a float.
- **FTEVM-14.5** `OP_CASE` jumps by b when the noted global equals a. Strings are equal when their texts are.
  The text of the noted global is read first, so when neither names a string the warning of FTEVM-5.2 is of
  the noted global.
- **FTEVM-14.6** `OP_CASERANGE` jumps by c when the noted global is from a to b, both included. A vector is when
  each of its components is.
- **FTEVM-14.7** `OP_CASERANGE` on strings stops the program with `OP_CASERANGE type not supported`.

## FTEVM-15 Calls and returns

**Source:** `pr_exec.c`, `PR_ExecuteProgram`, `PR_ExecuteCode`, `PR_EnterFunction`, `PR_LeaveFunction`,
`RUNAWAYCHECK`; `execloop.h`, `OP_CALL0`, `OP_DONE`.

- **FTEVM-15.1** The engine runs a function, a builtin included. When it cannot, it prints one of these and
  the program carries on:
  - `PR_ExecuteProgram: NULL function from exe`, for function 0 and one past the last. What follows
    `from` differs between FTE's own builds;
  - `PR_ExecuteProgram: tried branching into invalid progs (%#x)`, for a value whose top 8 bits are not 0;
  - `Bad builtin call number %i (from exe)`, for a builtin the engine does not have.
- **FTEVM-15.2** A call runs the function whose number is in a. The top 8 bits are the number of
  the program that has it (FTEVM-24.3). Number 0 stops the program with
  `NULL function from qc (inside %s).` Any other function there is none of stops it with
  `OP_CALL references invalid function in %s`.
- **FTEVM-15.3** `OP_CALL2H` to `OP_CALL8H` first copy the three slots of c to the second parameter, and
  `OP_CALL1H` to `OP_CALL8H` then copy the three slots of b to the first.
- **FTEVM-15.4** A function whose first statement is 0 or less is the builtin of that number without its sign.
  One the engine does not have stops the program with `Bad builtin call number - %i`, the number
  without its sign.
- **FTEVM-15.5** A function saves its locals on the local stack, above what its caller has pushed, and copies its
  parameters to its first locals. The call stack holds `FTEVM_MAX_STACK_DEPTH` functions, and one more stops
  the program with `Stack Overflow in %s`, the function called. Locals that do not fit on the local stack stop
  it with `PR_ExecuteProgram: locals stack overflow`.
- **FTEVM-15.6** `OP_DONE` and `OP_RETURN` copy the three slots of a to the return slots. Then the function's
  locals, and what its caller had pushed, are put back.
- **FTEVM-15.7** A run counts each of these: a call, a return, `OP_GOTO`, each `OP_IF_*` and `OP_IFNOT_*`
  whether it jumps or not, `OP_SWITCH_*`, and an `OP_CASE` or `OP_CASERANGE` that jumps. Number `FTEVM_RUNAWAY`
  stops the program with `runaway loop error`. id's counts every statement (VM-2.3).
- **FTEVM-15.8** When a program loads, each function it declares as builtin 0 is looked for by its name among the
  engine's builtins, and is that builtin from then on. Function 0 is not looked for. One the engine has not got
  stays builtin 0, and calling it is an error of the engine's (FTEBI-1.5).

## FTEVM-16 Frames and random numbers

**Source:** `server/pr_cmds.c`, `StateOp`, `CStateOp`, `CWStateOp`, `ThinkTimeOp`; `initlib.c`, `ProgsToEdict`;
`execloop.h`, `OP_RAND0`.

- **FTEVM-16.1** `OP_STATE` sets `frame` of `self` to a, `think` to the function in b, and `nextthink` to `time`
  plus 0.1, or plus 0.05 in Hexen II. The sum is made as a double.
- **FTEVM-16.2** When `self` is not less than the most entities the engine can have, `OP_STATE`, `OP_CSTATE`
  and `OP_CWSTATE` print `Bad entity index %i` and change the world.
- **FTEVM-16.3** `OP_CSTATE` moves `frame` of `self` one on from a towards b, and `OP_CWSTATE` moves `weaponframe`.
  A frame outside a to b becomes a. A frame that would pass b becomes a as well, and only then is
  the global `cycle_wrapped`, when the program has it, 1.0. Otherwise it is 0.0. `think` becomes the
  running function, and `nextthink` is as FTEVM-16.1 says.
- **FTEVM-16.4** `OP_THINKTIME` sets `nextthink` of the entity in a to `time` plus the float in b.
- **FTEVM-16.5** `OP_RAND0` gives a random number from 0 up to but not 1: the low 15 bits of `rand`, divided by
  32768. `OP_RAND1` multiplies it by a. `OP_RAND2` gives a plus it times b less a.
- **FTEVM-16.6** `OP_RANDV0`, `OP_RANDV1` and `OP_RANDV2` do the same to each component with a number of its own.
  They divide by 32767, so a component can be 1.

## FTEVM-17 Errors and warnings

**Source:** `pr_exec.c`, `PR_HandleFault`, `PR_RunError`, `PR_RunWarning`, `PR_ExecRunWarning`; `pr_edict.c`,
`PR_GlobalStringNoContents`.

- **FTEVM-17.1** An error ends every run, nested ones included. The `%s` after `in` is the name of the running
  function. The message has no line feed at its end.
- **FTEVM-17.2** A warning is one line on the console, and the program carries on after the statement.
- **FTEVM-17.3** The array message of FTEVM-13.6 names the global by its number and, in parentheses, its name.
  Without a name it is `return_x` to `return_z` for the return slots, `parm0_x` to `parm7_z` for the
  parameters and `???` for another. Spaces pad it to 20 characters, and one more follows.

## FTEVM-18 Where this project differs

**Source:** this project; the C is named in each statement.

In these cases the C reads or writes memory that is not the program's, or stops the engine itself.

- **FTEVM-18.1** The bytes of FTEVM-2.4 that hold no field read as 0, and a store to them is dropped. FTE keeps
  its allocator's list there, which a program could overwrite.
- **FTEVM-18.2** A field number that is negative, or so large that four times it overflows, is no field
  (FTEVM-10.2, FTEVM-10.3). FTE's check, `(unsigned int)(i+1)*4 > ed->fieldsize`, lets some of them
  through.
- **FTEVM-18.3** `OP_DIV_I64` and `OP_DIV_U64` by 0, and `OP_DIV_I64` of the lowest long by -1, stop the program.
  In C they stop the engine with an exception on x86.
- **FTEVM-18.4** A statement past the last stops the program, and so does a global slot outside the
  program's memory (FTEVM-2). A slot past the zeros of FTEVM-2.2 but within the memory is the local
  stack's.
- **FTEVM-18.5** An opcode with bit 0x8000, which FTE's debugger sets to mark a breakpoint, is a bad opcode. FTE
  would run the opcode without the bit.
- **FTEVM-18.6** The function whose number is the count of functions is one there is none of (FTEVM-15.2). FTE's
  check, `fnum > pr_progs->numfunctions`, lets it through.
- **FTEVM-18.7** Only the line of a warning is printed (FTEVM-17.2). FTE's `PR_ExecRunWarning` prints the call
  stack after it, with `PR_StackTrace`, and may then stop the program in FTE's own debugger.
- **FTEVM-18.8** The bytes after the text of a new temporary string, up to the multiple of 4 that is its size,
  are 0. `PR_AllocTempStringLen` in `initlib.c` does not set them. The server gives it `BZ_Malloc`
  (`engine/common/zone.c`), which does not clear the memory, so in FTE they are what was there before.
- **FTEVM-18.9** When a function that a builtin runs is stopped (FTEVM-21.2), the function that called
  the builtin goes on. In FTE it stops too, because `PR_AbortStack` leaves the statement at -1. FTE
  never puts that function's locals back either.

## FTEVM-19 Number types

**Source:** `engine/qclib/progslib.h`, `etype_t`; `engine/qclib/pr_edict.c`, `ED_ParseEval`,
`PR_UglyValueString`, `ED_WriteGlobals`.

- **FTEVM-19.1** A definition may have one of five types past id's eight. Each has a number and a size
  in slots:
  - 8, `ev_integer`, an `int`: 1 slot;
  - 9, `ev_uint`, an `unsigned int`: 1 slot;
  - 10, `ev_int64`, a `long`: 2 slots, the low half first;
  - 11, `ev_uint64`, an `unsigned long`: 2 slots, the low half first;
  - 12, `ev_double`, a `double`: 2 slots, the low half first.
- **FTEVM-19.2** A map key or a saved game's value for a field or global of these types is read as C reads
  a number:
  - `ev_integer` with `strtol`, `ev_uint` with `strtoul`, `ev_int64` with `strtoll` and `ev_uint64` with
    `strtoull`, each in base 0. So `0x10` is 16 and `010` is 8. A number past the range of a `long`
    is the nearest one in it, and the 32-bit types keep the low 32 bits;
  - `ev_double` with `atof`.
- **FTEVM-19.3** A saved game holds the globals marked `DEF_SAVEGLOBAL` of these types, and the fields. A whole
  number is written in decimal. A double that equals its whole part is written as `%lli`, and another
  as `%f`. A pointer in a field is written as `%#x`, and is not read back.
- **FTEVM-19.4** A map key or a saved game's value for a field or global whose type is neither one of these
  nor one of id's is not read.

## FTEVM-20 Temporary strings

**Source:** `initlib.c`, `PR_AllocTempStringLen`, `PR_AllocTempString`, `PR_QCGC_Mark`, `PR_QCGC_Sweep`, `PR_RunGC`;
`pr_exec.c`, `PR_ExecuteProgram`.

- **FTEVM-20.1** Every text a builtin makes is a temporary string of its own, so an earlier result keeps its text. The
  string has the first number that is free from the last one given on, and then from 0. Its size is the text and a
  0, rounded up to a multiple of 4 bytes.
- **FTEVM-20.2** When a function the engine called returns, and no other is running, FTE may free temporary strings.
  It does so when both of these hold:
  - at least half of the numbers there is room for have a string;
  - the last number given is in the second half.

  It frees every string that no word of the program's memory has the value of, whatever the word is for. When half
  the numbers still have a string, the room doubles. When every number has one, the room doubles and grows by 1024.

## FTEVM-21 Stopping a run

**Source:** `pr_exec.c`, `PR_AbortStack`, `PR_ExecuteCode`.

- **FTEVM-21.2** A builtin can stop the run it was called from. Every function of the run returns, and
  the globals that their locals covered are put back. The return slots keep what they have.

## FTEVM-22 A watched word

**Source:** `pr_exec.c`, `PR_SetWatchPoint`, `LocateDebugTerm`, `PR_ExecuteCode`; `execloop.h`.

- **FTEVM-22.1** The engine can watch one word of the program's memory, as a float, a string or a
  whole number. A new one takes the place of the last.
- **FTEVM-22.2** The word is looked at before each statement, and when a run starts. When it has
  changed since the last look, a line on the console says so. The line names the function whose
  statement is next, or the engine for a change between two runs:
  - `Watch point hit in f, "name" changed from 1 to 2.`
  - `Watch point hit in f, "name" changed, now set to text.` for a string;
  - `Watch point "name" changed by engine from 1 to 2.`
  - `Watch point "name" set by engine to text.` for a string.

## FTEVM-24 Several programs in one machine

**Source:** `qclib/pr_multi.c`, `PR_SwitchProgsParms`, `PR_LoadProgs`, `QC_AddSharedVar`,
`QC_FlushProgsOffsets`, `QC_RegisterFieldVar`, `QC_AddSharedFieldVar`; `qclib/pr_edict.c`,
`PR_ReallyLoadProgs`, `ED_FindFunction`; `qclib/initlib.c`, `PR_FindFunc`, `PR_FindGlobal`,
`QC_FindPrefixedGlobals`; `qclib/execloop.h`; `server/pr_cmds.c`, `PR_LoadGlabalStruct`.

A program may add others while it runs. They have the same entities. FTEBI-52 says which builtins
and files add them.

- **FTEVM-24.1** The programs are numbered in the order they are added, from 0 for the first. The
  global `thisprogs` of a program is its number. The machine runs at most 64 programs.
- **FTEVM-24.2** Each program has its own strings, globals, statements and functions. An added
  program's strings and then its globals are in memory after what is there already, each part
  rounded up as the first program's strings are (FTEVM-2.1). So a pointer of one program reads and
  writes the other's. FTE puts them after the entities that there are. Ours have addresses of their
  own (FTEVM-2.8), which is all that differs.
- **FTEVM-24.3** When a program is added, its globals are changed to name what they are now:
  - A string that is not null gets the address of the text.
  - A function that is not 0 gets the program's number in its top 8 bits.
  - A pointer to a global gets the global's address.

  A string outside the program's strings stays as it is, and `PR_LoadProgs: invalid string value (%x
  >= %x) in '%s'` is printed.
- **FTEVM-24.4** A field of an added program is the field of the same name that the entities have. A
  name that no program has is a new field of every entity. That is possible only while the level's
  programs start (FTEBI-52.6), before its entities are read. New fields come after the last one,
  vectors before the rest, in the program's order.
- **FTEVM-24.5** A program may declare a function `extern`, and the function then is another
  program's. The file names such functions (PROGS-21.2). When the program is added, the global of
  each gets the function of that name in the first program that has it. When none has it, the global
  is 0, and `Warning: Runtime-linked function %s could not be found (loading %s)` is printed. In a
  file of the 32-bit layout it ends the game instead.
- **FTEVM-24.6** Programs may have globals in common. These are the ones declared `shared`, and the
  server's `self`, `other` and `time`. A shared global is known by its slot in the program that
  declares it, not by its name. When a function of another program is called, and when it returns,
  the slot of the program that goes on takes the value that it has in the one that stops. The
  parameters and the return value are in common always. A builtin reads and writes the first
  program's globals, whichever program calls it.
- **FTEVM-24.7** A program is not added in these cases, and the game goes on:
  - There are 64 programs, or memory is full.
  - No global of it holds a string (`You are trying to load a string-stripped progs as an addon.`).
  - It names an `extern` function and has no global for it (`requires the external function`).

  In these cases the game ends:
  - It has a new field, and the entities have been made (`Allocated too many additional fields after
    ents were inited.`).
  - A global in a file of a 32-bit layout names a field that nothing has (FTEVM-24.10).
- **FTEVM-24.8** The engine's own globals are the first program's: `self`, `time`, `v_forward`, the
  ones that a trace writes, and the rest. An added program reads those that it does not share with
  `externvalue`.
- **FTEVM-24.9** Some fields of an added program get a place by more than their name:
  - Two fields with one number in the program share their place, and so does a field with the number
    of a part of a vector. The second half of a 64-bit field is no such part: a field with its number
    is a new one.
  - A field whose type is not the one that the entities' field of that name has is a new field.
    `Field type mismatch on "%s". %i != %i` is printed, with the type that was there first. There
    are two exceptions. A float with the name of a vector is the vector's first part, and a float
    `message` prints nothing.
- **FTEVM-24.10** A global of type field in an added program takes the new number of the field that
  it is named after. In a 16-bit layout, id's or FTE's, a dot at the start of the global's name is
  passed over. In a 32-bit one it is part of the name. A global that is named after no field takes the
  new number of the field whose old number it holds. Any other keeps its value in a 16-bit layout, and
  in a 32-bit one it must be 0.
- **FTEVM-24.11** A game whose program has added others is not saved in id's format (PHYS-10.5), which
  has the globals of one program only (`PR_SaveEnts`, "Make sure there is only 1 progs loaded."). FTE
  then writes a format of its own. Ours refuses to save. A hub still keeps the levels of such a game
  (FTEVM-24.13).
- **FTEVM-24.12** A shared global, and a field of an added program, take the slots that FTE's table
  `type_size` (`qclib/qcc_cmdlib.c`) has for their type. A vector and a variant take 3, and a 64-bit
  number takes 2. A structure, a union, an accessor, an enumeration, a typedef and a bit field take
  none. Every other type takes 1.
- **FTEVM-24.13** A level that a hub keeps (H2-16) has the globals of every program. FTE's level cache
  has them so (`server/savegame.c`, `SV_SaveLevelCache`; `PR_SaveEnts`). Ours has Hexen II's file with
  these differences under FTE:
  - The globals of the first program and the entities are written as FTE writes them (FTEBI-16.8,
    FTEBI-16.5). A free entity is an empty block.
  - After the lines of FTEBI-30.12 comes, for each added program, the line `progs`, its number and its
    file in quotes, and then its globals.

  When the level is loaded, a program that the start of the level has not added is added. Then each one
  gets its globals, and the entities are read after that.

## FTEVM-25 Allocated memory

**Source:** `initlib.c`, `PR_memalloc`, `PRAddressableExtend`, `PR_memfree`, `PR_memrealloc`.

- **FTEVM-25.1** An allocation of n bytes is a block of n + 8 bytes, rounded up to a multiple of 64. The first free
  block that is long enough is used, and what it has left over is a free block. When none is, memory grows. The
  bytes of a new block are 0, and its address is the one after its first 8.
  Memory ends 4 bytes after the last block, so a pointer reaches the last bytes of a block (FTEVM-2.5).
- **FTEVM-25.2** To resize a block FTE allocates a new one, copies as many of the old one's bytes as fit, and frees
  the old one.
- **FTEVM-25.3** A block is freed by its address, and joins the free blocks beside it. An address that no block in use
  starts at frees nothing. FTE says which of these is wrong:
  - the 8 bytes before the address are not in memory;
  - no block in use starts there, as after it was freed.

## The opcodes

Each opcode from 66 to 281 and the statement that says what it does:

| Opcodes | Names | Statement |
| --- | --- | --- |
| 66 to 67 | `OP_MULSTORE_F`, `OP_MULSTORE_VF` | FTEVM-9.3 |
| 68 to 69 | `OP_MULSTOREP_F`, `OP_MULSTOREP_VF` | FTEVM-12.7 |
| 70 | `OP_DIVSTORE_F` | FTEVM-9.3 |
| 71 | `OP_DIVSTOREP_F` | FTEVM-12.7 |
| 72 to 73 | `OP_ADDSTORE_F`, `OP_ADDSTORE_V` | FTEVM-9.3 |
| 74 to 75 | `OP_ADDSTOREP_F`, `OP_ADDSTOREP_V` | FTEVM-12.7 |
| 76 to 77 | `OP_SUBSTORE_F`, `OP_SUBSTORE_V` | FTEVM-9.3 |
| 78 to 79 | `OP_SUBSTOREP_F`, `OP_SUBSTOREP_V` | FTEVM-12.7 |
| 80 to 84 | `OP_FETCH_GBL_F`, `OP_FETCH_GBL_V`, `OP_FETCH_GBL_S`, `OP_FETCH_GBL_E`, `OP_FETCH_GBL_FNC` | FTEVM-13.6 |
| 85 to 86 | `OP_CSTATE`, `OP_CWSTATE` | FTEVM-16.3 |
| 87 | `OP_THINKTIME` | FTEVM-16.4 |
| 88 | `OP_BITSETSTORE_F` | FTEVM-9.3 |
| 89 | `OP_BITSETSTOREP_F` | FTEVM-12.7 |
| 90 | `OP_BITCLRSTORE_F` | FTEVM-9.3 |
| 91 | `OP_BITCLRSTOREP_F` | FTEVM-12.7 |
| 92 to 94 | `OP_RAND0`, `OP_RAND1`, `OP_RAND2` | FTEVM-16.5 |
| 95 to 97 | `OP_RANDV0`, `OP_RANDV1`, `OP_RANDV2` | FTEVM-16.6 |
| 98 to 102 | `OP_SWITCH_F`, `OP_SWITCH_V`, `OP_SWITCH_S`, `OP_SWITCH_E`, `OP_SWITCH_FNC` | FTEVM-14.4 |
| 103 | `OP_CASE` | FTEVM-14.5 |
| 104 | `OP_CASERANGE` | FTEVM-14.6 |
| 105 to 112 | `OP_CALL1H`, `OP_CALL2H`, `OP_CALL3H`, `OP_CALL4H`, `OP_CALL5H`, `OP_CALL6H`, `OP_CALL7H`, `OP_CALL8H` | FTEVM-15.3 |
| 113 | `OP_STORE_I` | FTEVM-9.1 |
| 114 to 115 | `OP_STORE_IF`, `OP_STORE_FI` | FTEVM-9.2 |
| 116 | `OP_ADD_I` | FTEVM-6.3 |
| 117 to 118 | `OP_ADD_FI`, `OP_ADD_IF` | FTEVM-6.5 |
| 119 | `OP_SUB_I` | FTEVM-6.3 |
| 120 to 121 | `OP_SUB_FI`, `OP_SUB_IF` | FTEVM-6.5 |
| 122 | `OP_CONV_ITOF` | FTEVM-7.4 |
| 123 | `OP_CONV_FTOI` | FTEVM-7.5 |
| 124 to 125 | `OP_LOADP_ITOF`, `OP_LOADP_FTOI` | FTEVM-11.6 |
| 126 | `OP_LOAD_I` | FTEVM-10.2 |
| 127 | `OP_STOREP_I` | FTEVM-12.2 |
| 128 to 129 | `OP_STOREP_IF`, `OP_STOREP_FI` | FTEVM-12.6 |
| 130 to 131 | `OP_BITAND_I`, `OP_BITOR_I` | FTEVM-6.7 |
| 132 to 133 | `OP_MUL_I`, `OP_DIV_I` | FTEVM-6.3 |
| 134 to 135 | `OP_EQ_I`, `OP_NE_I` | FTEVM-8.3 |
| 136 to 137 | `OP_IFNOT_S`, `OP_IF_S` | FTEVM-14.3 |
| 138 | `OP_NOT_I` | FTEVM-8.3 |
| 139 | `OP_DIV_VF` | FTEVM-6.2 |
| 140 | `OP_BITXOR_I` | FTEVM-6.7 |
| 141 to 142 | `OP_RSHIFT_I`, `OP_LSHIFT_I` | FTEVM-6.8 |
| 143 | `OP_GLOBALADDRESS` | FTEVM-13.1 |
| 144 | `OP_ADD_PIW` | FTEVM-13.2 |
| 145 to 151 | `OP_LOADA_F`, `OP_LOADA_V`, `OP_LOADA_S`, `OP_LOADA_ENT`, `OP_LOADA_FLD`, `OP_LOADA_FNC`, `OP_LOADA_I` | FTEVM-13.3 |
| 152 | `OP_STORE_P` | FTEVM-9.1 |
| 153 | `OP_LOAD_P` | FTEVM-10.2 |
| 154 to 160 | `OP_LOADP_F`, `OP_LOADP_V`, `OP_LOADP_S`, `OP_LOADP_ENT`, `OP_LOADP_FLD`, `OP_LOADP_FNC`, `OP_LOADP_I` | FTEVM-11.2 |
| 161 to 174 | `OP_LE_I`, `OP_GE_I`, `OP_LT_I`, `OP_GT_I`, `OP_LE_IF`, `OP_GE_IF`, `OP_LT_IF`, `OP_GT_IF`, `OP_LE_FI`, `OP_GE_FI`, `OP_LT_FI`, `OP_GT_FI`, `OP_EQ_IF`, `OP_EQ_FI` | FTEVM-8.3 |
| 175 | `OP_ADD_SF` | FTEVM-6.6 |
| 176 | `OP_SUB_S` | FTEVM-6.3 |
| 177 | `OP_STOREP_C` | FTEVM-12.2 |
| 178 | `OP_LOADP_C` | FTEVM-11.2 |
| 179 to 180 | `OP_MUL_IF`, `OP_MUL_FI` | FTEVM-6.5 |
| 181 to 182 | `OP_MUL_VI`, `OP_MUL_IV` | FTEVM-6.2 |
| 183 to 184 | `OP_DIV_IF`, `OP_DIV_FI` | FTEVM-6.5 |
| 185 to 188 | `OP_BITAND_IF`, `OP_BITOR_IF`, `OP_BITAND_FI`, `OP_BITOR_FI` | FTEVM-6.7 |
| 189 to 196 | `OP_AND_I`, `OP_OR_I`, `OP_AND_IF`, `OP_OR_IF`, `OP_AND_FI`, `OP_OR_FI`, `OP_NE_IF`, `OP_NE_FI` | FTEVM-8.3 |
| 197 to 203 | `OP_GSTOREP_I`, `OP_GSTOREP_F`, `OP_GSTOREP_ENT`, `OP_GSTOREP_FLD`, `OP_GSTOREP_S`, `OP_GSTOREP_FNC`, `OP_GSTOREP_V` | FTEVM-13.5 |
| 204 | `OP_GADDRESS` | FTEVM-13.7 |
| 205 to 210 | `OP_GLOAD_I`, `OP_GLOAD_F`, `OP_GLOAD_FLD`, `OP_GLOAD_ENT`, `OP_GLOAD_S`, `OP_GLOAD_FNC` | FTEVM-13.4 |
| 211 | `OP_BOUNDCHECK` | FTEVM-13.8 |
| 212 | `OP_UNUSED` | FTEVM-3.2 |
| 213 | `OP_PUSH` | FTEVM-13.9 |
| 214 | `OP_POP` | FTEVM-3.2 |
| 215 | `OP_SWITCH_I` | FTEVM-14.4 |
| 216 | `OP_GLOAD_V` | FTEVM-13.4 |
| 217 to 218 | `OP_IF_F`, `OP_IFNOT_F` | FTEVM-14.2 |
| 219 to 222 | `OP_STOREF_V`, `OP_STOREF_F`, `OP_STOREF_S`, `OP_STOREF_I` | FTEVM-10.3 |
| 223 | `OP_STOREP_I8` | FTEVM-12.2 |
| 224 | `OP_LOADP_U8` | FTEVM-11.2 |
| 225 to 226 | `OP_LE_U`, `OP_LT_U` | FTEVM-8.3 |
| 227 | `OP_DIV_U` | FTEVM-6.4 |
| 228 | `OP_RSHIFT_U` | FTEVM-6.8 |
| 229 to 235 | `OP_ADD_I64`, `OP_SUB_I64`, `OP_MUL_I64`, `OP_DIV_I64`, `OP_BITAND_I64`, `OP_BITOR_I64`, `OP_BITXOR_I64` | FTEVM-7.1 |
| 236 to 237 | `OP_LSHIFT_I64I`, `OP_RSHIFT_I64I` | FTEVM-7.2 |
| 238 to 243 | `OP_LE_I64`, `OP_LT_I64`, `OP_EQ_I64`, `OP_NE_I64`, `OP_LE_U64`, `OP_LT_U64` | FTEVM-8.3 |
| 244 | `OP_DIV_U64` | FTEVM-7.1 |
| 245 | `OP_RSHIFT_U64I` | FTEVM-7.2 |
| 246 | `OP_STORE_I64` | FTEVM-9.1 |
| 247 | `OP_STOREP_I64` | FTEVM-12.2 |
| 248 | `OP_STOREF_I64` | FTEVM-10.3 |
| 249 | `OP_LOAD_I64` | FTEVM-10.2 |
| 250 | `OP_LOADA_I64` | FTEVM-13.3 |
| 251 | `OP_LOADP_I64` | FTEVM-11.2 |
| 252 to 257 | `OP_CONV_UI64`, `OP_CONV_II64`, `OP_CONV_I64I`, `OP_CONV_FD`, `OP_CONV_DF`, `OP_CONV_I64F` | FTEVM-7.4 |
| 258 | `OP_CONV_FI64` | FTEVM-7.5 |
| 259 | `OP_CONV_I64D` | FTEVM-7.4 |
| 260 | `OP_CONV_DI64` | FTEVM-7.5 |
| 261 to 264 | `OP_ADD_D`, `OP_SUB_D`, `OP_MUL_D`, `OP_DIV_D` | FTEVM-7.3 |
| 265 to 268 | `OP_LE_D`, `OP_LT_D`, `OP_EQ_D`, `OP_NE_D` | FTEVM-8.3 |
| 269 | `OP_STOREP_I16` | FTEVM-12.2 |
| 270 to 272 | `OP_LOADP_I16`, `OP_LOADP_U16`, `OP_LOADP_I8` | FTEVM-11.2 |
| 273 to 275 | `OP_BITEXTEND_I`, `OP_BITEXTEND_U`, `OP_BITCOPY_I` | FTEVM-6.9 |
| 276 | `OP_CONV_UF` | FTEVM-7.4 |
| 277 | `OP_CONV_FU` | FTEVM-7.7 |
| 278 | `OP_CONV_U64D` | FTEVM-7.4 |
| 279 | `OP_CONV_DU64` | FTEVM-7.6 |
| 280 | `OP_CONV_U64F` | FTEVM-7.4 |
| 281 | `OP_CONV_FU64` | FTEVM-7.6 |

## Test vectors

[`vectors/fte-vm/`](vectors/fte-vm/README.md) holds small programs and what FTE's virtual machine did
with them, recorded from FTE's own code by `cargo xtask oracles fte --record` on 2026-12-29. The same
command compares random programs in both.
