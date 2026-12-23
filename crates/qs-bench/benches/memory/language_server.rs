// SPDX-License-Identifier: GPL-3.0-or-later

//! The language server run in this process, its client's messages written here.

use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};

use qs_workbench::FsLoader;
use quakec_lsp::uri;
use serde_json::{Value, json};

use crate::KEPT_BYTES;
use crate::heap::{Held, Rounds, Soak};

/// The client's side of the server's input: the messages that open the project, then a round's at
/// a time. The server reads the next round once it has answered the one before, so that is when a
/// round has ended.
struct Client {
    file: String,
    text: String,
    soak: Soak,
    rounds: u32,
    sent: u32,
    pending: Vec<u8>,
    at: usize,
    held: Option<Held>,
    freed: Rounds,
    kept: Vec<Vec<u8>>,
}

/// What a round adds before the file's text, and where its use of a name is.
const LINE: &str = "void() soaked = { self.health = self.speed; };\n";
const USE: usize = 23;

impl Client {
    fn new(dir: &Path, file: &Path, (rounds, freed): (u32, Rounds)) -> Self {
        let text = std::fs::read_to_string(file).expect("the project's file reads");
        let mut client = Self {
            file: uri::from_path(file),
            text,
            soak: Soak::new(),
            rounds,
            sent: 0,
            pending: Vec::new(),
            at: 0,
            held: None,
            freed,
            kept: Vec::new(),
        };
        client.send(&json!({
            "id": 0, "method": "initialize",
            "params": {
                "processId": null, "rootUri": uri::from_path(dir), "capabilities": {},
            },
        }));
        client.send(&json!({ "method": "initialized", "params": {} }));
        client.send(&json!({
            "method": "textDocument/didOpen",
            "params": { "textDocument": {
                "uri": client.file, "languageId": "quakec", "version": 0, "text": client.text,
            }},
        }));
        client
    }

    fn send(&mut self, message: &Value) {
        let mut message = message.clone();
        message["jsonrpc"] = json!("2.0");
        let body = message.to_string();
        let header = format!("Content-Length: {}\r\n\r\n", body.len());
        self.pending.extend([header, body].concat().into_bytes());
    }

    /// The edit of round `n`, which adds [`LINE`] or takes it away again, then completion, hover and
    /// references at the edit.
    fn round(&mut self, n: u32) {
        let edited = if n.is_multiple_of(2) {
            [LINE, &self.text].concat()
        } else {
            self.text.clone()
        };
        let document = json!({ "uri": self.file });
        self.send(&json!({
            "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": self.file, "version": n + 1 },
                "contentChanges": [{ "text": edited }],
            },
        }));
        let position = json!({ "line": 0, "character": USE });
        for method in ["completion", "hover", "references"] {
            self.send(&json!({
                "id": n + 1, "method": format!("textDocument/{method}"),
                "params": {
                    "textDocument": document, "position": position,
                    "context": { "includeDeclaration": true, "triggerKind": 1 },
                },
            }));
        }
    }

    /// Writes the next messages once the server has read every one.
    fn refill(&mut self) {
        self.pending.clear();
        self.at = 0;
        if self.sent > 0 && self.held.is_none() {
            self.soak.ended();
        }
        if self.sent < self.rounds {
            self.freed.keep(&mut self.kept, || vec![1_u8; KEPT_BYTES]);
            self.round(self.sent);
            self.sent += 1;
        } else if self.held.is_none() {
            self.held = Some(self.soak.held());
            self.send(&json!({ "id": -1, "method": "shutdown" }));
            self.send(&json!({ "method": "exit" }));
        }
    }
}

impl Read for Client {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.fill_buf()?.read(buf)?;
        self.consume(n);
        Ok(n)
    }
}

impl BufRead for Client {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.at == self.pending.len() {
            self.refill();
        }
        Ok(self.pending.get(self.at..).unwrap_or_default())
    }

    fn consume(&mut self, amount: usize) {
        self.at += amount;
    }
}

/// The server's answers, each looked at and dropped.
struct Answers {
    /// How many requests were answered with something found.
    found: u32,
}

impl Write for Answers {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let text = String::from_utf8_lossy(bytes);
        if text.contains("\"error\":") {
            return Err(std::io::Error::other(format!("the server refused: {text}")));
        }
        if text.contains("\"result\":") && !text.contains("\"result\":null") {
            self.found += 1;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The server on `project`, whose file `project.1` is edited each round.
pub(crate) fn soak((dir, file): &(PathBuf, PathBuf), rounds: u32, freed: Rounds) -> Held {
    let mut client = Client::new(dir, file, (rounds, freed));
    let mut answers = Answers { found: 0 };
    let exit = quakec_lsp::run(FsLoader, &mut client, &mut answers).expect("the server runs");
    assert_eq!(exit, quakec_lsp::Exit::Success, "the server ends cleanly");
    assert!(
        answers.found >= rounds * 2,
        "the server found something for {} requests of {rounds} rounds",
        answers.found
    );
    client.held.expect("every round ran")
}
