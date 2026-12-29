# qc-trace

A record of a QuakeC program's run: for each instruction, the function it is in, and the globals, fields and engine
calls that it changed or made.

It is how we prove that our VM is right. Our VM and id's both record the same program, and the two records are
compared.

- **Layer:** L1 VM. It depends on no other crate here.
- **Spec sections:** [`trace.md`](../../docs/spec/trace.md), with examples in
  [`docs/spec/vectors/trace/`](../../docs/spec/vectors/trace/README.md). The format is our own.

A `Trace` has a header and a list of `Record`s (`record.rs`). A record is most often a `Step`, which is one instruction. The others
say that a run began or ended, or that it failed.

The same trace can be written in two ways:

| Form | File | For |
| --- | --- | --- |
| Binary | `binary.rs`: `encode` and `decode` | The comparison. It is small, and there is only one way to write each trace |
| JSON, one record to a line | `json.rs`: `to_json` and `from_json` | A person to read |

The two VMs keep entities and strings at different places in memory. So the format says how to write such a value for
both to agree.

[`qc-vm`](../qc-vm/README.md) records our VM. The program in [`oracles/`](../../oracles/README.md) records id's, in C.
`cargo xtask differential` compares them.

## Tests

For random traces, reading what was written gives the trace back in both forms. Any bytes that `decode` accepts are
the bytes that `encode` gives.
