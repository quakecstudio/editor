# qs-models

Connects the built-in agent to an AI model. You choose the model and bring your own key. We have no account for you and
we collect nothing.

[`qs-agent`](../qs-agent/README.md) has the agent itself. It asks for a `Model`, and this crate has three:

| `ProviderKind` | What it talks to | Address, unless you give one |
| --- | --- | --- |
| `Anthropic` | Anthropic's Messages API | `https://api.anthropic.com` |
| `OpenAiCompatible` | OpenAI's chat completions, which many others offer too | `https://api.openai.com/v1` |
| `Ollama` | A model on your own computer. It needs no key, and nothing leaves the computer | `http://localhost:11434/v1` |

- **Layer:** L6 agent.
- **Spec sections:** none. Each file cites the provider's own reference.

## One reply

1. `ProviderModel::connect` takes a `ProviderConfig` and reads the key.
2. The conversation and the commands that the agent may use are written as the provider wants them. A command's name
   has a `.`, which providers do not allow, so `edit.stage_change` is sent as `edit_stage_change`.
3. The answer comes a piece at a time. `stream.rs` shows each piece and puts them together again, so that the rest of
   the code sees one answer.

## Your key

The key is kept in the system's own store: the Keychain on macOS, the Credential Manager on Windows, and the Secret
Service on Linux. It is never written anywhere else:

- `ProviderConfig`, which goes in the settings file, has no place for it.
- `Secret` prints as `<redacted>`, so a log or a crash record cannot show it.
- No error holds the headers of a request.

Keep it so when you change something here.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs` | `ProviderConfig`, `ProviderModel` and `Secret` |
| `anthropic.rs`, `openai.rs` | What each kind of provider is sent, and how its answer is read |
| `stream.rs` | An answer that comes in pieces |
| `http.rs` | Sending a request. The tests put a made-up `Transport` here |
| `keys.rs` | `Keychain`, and `MemoryKeys` for tests |
