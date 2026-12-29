# qs-log

Writes our log files. A program calls `init` once when it starts. After that, every crate logs with the macros of the
`tracing` crate, such as `info!`.

```rust
qs_log::init(&qs_log::LogConfig::for_app(&qs_paths::current()?))
```

- **Layer:** L0 formats. It asks [`qs-paths`](../qs-paths/README.md) where the logs go.
- **Spec sections:** none. The plan asks for it as requirement QA-7.

## What it promises

| What | How |
| --- | --- |
| A crash loses almost nothing | Each line is written at once |
| The logs stay small | A file is closed at 5 MiB and five are kept, so 25 MiB at most |
| A crash leaves a record | A panic writes `crash-<time>-<pid>.log`, with the place and the calls that led to it |
| You choose how much is logged | `RUST_LOG`, such as `info,qs_vm=trace`. It is `info` when you set nothing |

The desktop app writes `quakec-studio.log`. Another program names its own file with `LogConfig::file_stem`.

## Your code is never logged

People send us logs, so a log must not hold their work. Three rules see to that:

1. **Wrap it.** Put QuakeC, map text or anything else that a user wrote in `SourceText`. It prints only its length.
2. **Some names are always hidden.** A field called `text`, `source`, `content` or the like is hidden, whatever is in
   it. `SOURCE_FIELD_NAMES` lists them.
3. **A panic's message is not written.** Only its length is, because the message can hold anything.

There is one gap: text put straight into a message, as in `info!("{}", text)`, is not caught. Wrap it.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs` | `LogConfig` and `init` |
| `layer.rs` | Turning an event into a line |
| `writer.rs` | The file, and starting a new one |
| `redact.rs` | `SourceText` |
| `panic.rs` | The crash record |
| `time.rs` | Times for lines and file names |
