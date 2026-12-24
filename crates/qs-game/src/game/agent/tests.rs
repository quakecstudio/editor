// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::unwrap_in_result,
    clippy::panic_in_result_fn,
    reason = "test code: a failed unwrap, index or panic is a failed test"
)]

use qs_bots::{Stride, Walk};
use qs_bridge::{
    Answer, ErrorCode, Host as _, Id, MOST_ADVANCE_FRAMES, Message, RpcError, Session, ViewTurn,
    check_schema,
};
use qs_client::{Client, MissionPacks};
use qs_sim::input::Button;
use qs_sim::{Body, ClientCommand};
use qs_units::{Bounds, Vec3};
use serde_json::{Value, json};

use super::goto::{Goal, WalkEnd, Walking};
use super::{Advance, AdvanceEnd, Course, LetGo, Openings};
use crate::game::tests::{CRATE, events_named, float_field, game_with, source_line};
use crate::game::{Game, PlayerCopy, PlayerSide, Server, State};

/// `method` with `params` through the session, answered now; a result is checked against its
/// schema.
fn call(
    game: &mut Game,
    session: &mut Session,
    method: &str,
    params: &Value,
) -> Result<Value, RpcError> {
    let content = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let request = Message::parse(content.to_string().as_bytes()).unwrap();
    let Some(Message::Response { outcome, .. }) = session.handle(game, request).response else {
        panic!("{method} was not answered now");
    };
    if let Ok(result) = &outcome {
        check_schema(&format!("{method}.result"), result).unwrap();
    }
    outcome
}

/// An `advance` of `frames` asked of `game` directly, as the session passes it on.
fn advance(game: &mut Game, id: i64, frames: u32) -> Answer {
    game.call(&Id::Number(id), "advance", &json!({ "frames": frames }))
}

/// The answer to request `id` among the responses `game` made later, the digest read from a
/// client that has read nothing (AGPLAY-2.2).
fn answered(game: &mut Game, id: i64) -> Option<Value> {
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    game.take_responses()
        .into_iter()
        .find(|(answered, _)| *answered == Id::Number(id))
        .map(|(_, outcome)| outcome.unwrap())
}

// spec AGPLAY-1.2: each button newly held runs its `+` command and each let go its `-` command,
// the client's commands a bound key's line meets; one held still runs nothing
#[test]
fn held_buttons_are_the_keys_plus_and_minus_commands() {
    let (mut game, mut session) = game_with("");
    let held = json!({ "buttons": ["forward", "jump"] });
    let result = call(&mut game, &mut session, "input", &held).unwrap();
    assert!(result["time"].is_number());
    assert_eq!(
        game.world_mut().take_client_commands(),
        [
            ClientCommand::Press(Button::Forward, None),
            ClientCommand::Press(Button::Jump, None)
        ]
    );
    call(
        &mut game,
        &mut session,
        "input",
        &json!({ "buttons": ["jump"] }),
    )
    .unwrap();
    assert_eq!(
        game.world_mut().take_client_commands(),
        [ClientCommand::Release(Button::Forward, None)]
    );
    call(
        &mut game,
        &mut session,
        "input",
        &json!({ "turn": { "by": [0, 5] } }),
    )
    .unwrap();
    assert!(
        game.world_mut().take_client_commands().is_empty(),
        "no buttons given leaves them as they are"
    );
    call(&mut game, &mut session, "input", &json!({ "buttons": [] })).unwrap();
    assert_eq!(
        game.world_mut().take_client_commands(),
        [ClientCommand::Release(Button::Jump, None)]
    );
}

// spec AGPLAY-1.2, AGPLAY-1.4: crouch and the inventory are Hexen II's; in Quake they are
// refused with -32602 and nothing runs
#[test]
fn quake_has_no_crouch_and_no_inventory() {
    let (mut game, mut session) = game_with("");
    for params in [
        json!({ "buttons": ["forward", "crouch"] }),
        json!({ "inventory": "use" }),
    ] {
        let refused = call(&mut game, &mut session, "input", &params).unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidParams, "{params}");
    }
    assert!(game.world_mut().take_client_commands().is_empty());
    let unknown = call(
        &mut game,
        &mut session,
        "input",
        &json!({ "buttons": ["fly"] }),
    );
    assert_eq!(unknown.unwrap_err().code, ErrorCode::InvalidParams);
}

// spec AGPLAY-1.4: an impulse runs `impulse <n>`, as a bound key's line does
#[test]
fn an_impulse_is_the_impulse_command() {
    let (mut game, mut session) = game_with("");
    call(&mut game, &mut session, "input", &json!({ "impulse": 7 })).unwrap();
    assert_eq!(
        game.world_mut().take_client_commands(),
        [ClientCommand::Impulse(7)]
    );
}

// spec AGPLAY-1.3: a turn waits for the next move, taken once
#[test]
fn a_turn_waits_for_the_next_move() {
    let (mut game, mut session) = game_with("");
    call(
        &mut game,
        &mut session,
        "input",
        &json!({ "turn": { "to": [10, 90] } }),
    )
    .unwrap();
    assert_eq!(game.take_turn(), Some(ViewTurn::To([10.0, 90.0])));
    assert_eq!(game.take_turn(), None);
}

// spec AGPLAY-1.5: an advance pauses a running game first, runs the frames asked for while the
// game is paused and answers once they have run; the clock then stays stopped
// spec AGPLAY-1.6: the answer is the frames run, how it ended and the time
#[test]
fn an_advance_runs_its_frames_on_the_stopped_clock() {
    let (mut game, _session) = game_with("");
    assert!(matches!(advance(&mut game, 7, 3), Answer::Later));
    assert!(game.paused(), "paused first");
    let paused: Vec<Value> = game
        .take_events()
        .into_iter()
        .filter(|(method, _)| *method == "state/changed")
        .map(|(_, params)| params)
        .collect();
    assert_eq!(paused.len(), 1);
    assert_eq!(paused[0]["state"], "paused");
    assert_eq!(paused[0]["reason"], "pause");
    let start = game.world().time();
    assert!(!game.stands(), "an advance runs frames");
    for frame in 1..=3 {
        assert!(game.frame(1.0 / 72.0));
        let answer = answered(&mut game, 7);
        assert_eq!(answer.is_some(), frame == 3, "frame {frame}");
        if let Some(answer) = answer {
            check_schema("advance.result", &answer).unwrap();
            assert_eq!(answer["frames"], 3);
            assert_eq!(answer["end"], "done");
            assert!(answer["time"].as_f64().unwrap() > start);
        }
    }
    assert!(game.stands() && game.paused());
    assert!(!game.frame(1.0 / 72.0), "the clock stays stopped");
}

// spec AGPLAY-1.5: an advance while one runs, with frames out of range, or with no level is
// refused with -32602 and nothing runs
#[test]
fn an_advance_that_cannot_run_is_refused() {
    let (mut game, mut session) = game_with("");
    assert!(matches!(advance(&mut game, 1, 2), Answer::Later));
    let Answer::Now(Err(second)) = advance(&mut game, 2, 2) else {
        panic!("a second advance is refused");
    };
    assert_eq!(second.code, ErrorCode::InvalidParams);
    for frames in [0, MOST_ADVANCE_FRAMES + 1] {
        let refused = call(
            &mut game,
            &mut session,
            "advance",
            &json!({ "frames": frames }),
        );
        assert_eq!(
            refused.unwrap_err().code,
            ErrorCode::InvalidParams,
            "{frames}"
        );
    }
    let (mut idle, _) = game_with("");
    idle.shut_down_server();
    let Answer::Now(Err(no_level)) = advance(&mut idle, 3, 1) else {
        panic!("no level runs");
    };
    assert_eq!(no_level.code, ErrorCode::InvalidParams);
}

// spec AGPLAY-1.6: a frame that fails ends the advance with `error`, after the frames run
#[test]
fn a_failed_frame_ends_the_advance() {
    let (mut game, _session) = game_with("{\n\"classname\" \"info_fail\"\n}\n");
    assert!(matches!(advance(&mut game, 4, 100), Answer::Later));
    let mut answer = None;
    for _ in 0..100 {
        game.frame(1.0 / 72.0);
        answer = answered(&mut game, 4);
        if answer.is_some() {
            break;
        }
    }
    let answer = answer.unwrap();
    assert_eq!(answer["end"], "error");
    assert!(answer["frames"].as_u64().unwrap() < 100);
    assert!(game.paused());
}

// spec AGPLAY-1.6: a server that stops under an advance ends it with `no_level`
#[test]
fn an_advance_with_no_level_left_ends() {
    let (mut game, _session) = game_with("");
    assert!(matches!(advance(&mut game, 5, 10), Answer::Later));
    game.frame(1.0 / 72.0);
    game.shut_down_server();
    game.frame(1.0 / 72.0);
    let answer = answered(&mut game, 5).unwrap();
    assert_eq!(answer["end"], "no_level");
    assert_eq!(answer["frames"], 2);
}

// spec AGPLAY-1.2, AGPLAY-1.5: the next level keeps the buttons held and the advance counting
#[test]
fn the_next_level_keeps_the_buttons_and_the_advance() {
    let (mut old, mut session) = game_with("");
    call(
        &mut old,
        &mut session,
        "input",
        &json!({ "buttons": ["forward"] }),
    )
    .unwrap();
    assert!(matches!(advance(&mut old, 6, 2), Answer::Later));
    old.frame(1.0 / 72.0);
    let (mut next, mut next_session) = game_with("");
    next.carry_from(old);
    assert!(next.advancing());
    next.frame(1.0 / 72.0);
    assert_eq!(answered(&mut next, 6).unwrap()["frames"], 2);
    next.world_mut().take_client_commands();
    call(
        &mut next,
        &mut next_session,
        "input",
        &json!({ "buttons": [] }),
    )
    .unwrap();
    assert_eq!(
        next.world_mut().take_client_commands(),
        [ClientCommand::Release(Button::Forward, None)],
        "forward was still held"
    );
}

// spec AGPLAY-1.1: input and advance are offered as capabilities, and refused with -32008 while
// a frame is stopped at a statement
#[test]
fn input_and_advance_wait_for_a_stopped_frame_to_end() {
    let (mut game, mut session) = game_with("");
    assert!(game.capabilities().accepts("input") && game.capabilities().accepts("advance"));
    call(&mut game, &mut session, "pause", &json!({})).unwrap();
    call(
        &mut game,
        &mut session,
        "step",
        &json!({ "kind": "statement" }),
    )
    .unwrap();
    let held = call(
        &mut game,
        &mut session,
        "input",
        &json!({ "buttons": ["forward"] }),
    );
    assert_eq!(held.unwrap_err().code, ErrorCode::StoppedInFrame);
    let Answer::Now(Err(stopped)) = advance(&mut game, 2, 1) else {
        panic!("advance is refused at once");
    };
    assert_eq!(stopped.code, ErrorCode::StoppedInFrame);
    assert!(game.world_mut().take_client_commands().is_empty());
}

// spec AGPLAY-1.10: a field set while paused applies when an advance starts, before its first
// frame, as resume applies it; the game stays paused
#[test]
fn an_edit_held_while_paused_applies_when_an_advance_starts() {
    let (mut game, mut session) = game_with(CRATE);
    call(&mut game, &mut session, "pause", &json!({})).unwrap();
    let count = json!({ "edict": 2, "field": "count", "value": { "type": "float", "value": 7 } });
    let Answer::Now(Ok(held)) = game.call(&Id::Number(2), "field/set", &count) else {
        panic!("field/set is answered now");
    };
    assert_eq!(held["applied"], "on_resume");
    assert_eq!(
        float_field(&mut game, &mut session, 2, "count"),
        3.0,
        "the crate's own count, the edit held"
    );
    assert!(matches!(advance(&mut game, 3, 1), Answer::Later));
    assert_eq!(
        float_field(&mut game, &mut session, 2, "count"),
        7.0,
        "applied before the first frame"
    );
    assert!(game.paused(), "still paused");
}

// spec AGPLAY-2.1: `state` takes a radius above 0, refusing another at once; a good one is
// answered once the client has read the frame's messages, checked against its schema
#[test]
fn state_takes_a_radius_above_zero_and_answers_later() {
    let (mut game, _session) = game_with("");
    for radius in [json!(0), json!(-5), json!("far"), json!(true)] {
        let Answer::Now(Err(refused)) =
            game.call(&Id::Number(1), "state", &json!({ "radius": radius }))
        else {
            panic!("radius {radius} is refused at once");
        };
        assert_eq!(refused.code, ErrorCode::InvalidParams);
    }
    // spec AGPLAY-5.9: a look that is neither wide nor close is refused at once too
    for look in [json!("hard"), json!(32), json!(true)] {
        let Answer::Now(Err(refused)) =
            game.call(&Id::Number(1), "state", &json!({ "look": look }))
        else {
            panic!("look {look} is refused at once");
        };
        assert_eq!(refused.code, ErrorCode::InvalidParams);
    }
    for params in [
        json!({}),
        json!({ "radius": 64.5 }),
        json!({ "look": "close" }),
    ] {
        assert!(matches!(
            game.call(&Id::Number(2), "state", &params),
            Answer::Later
        ));
        let state = answered(&mut game, 2).unwrap();
        check_schema("state.result", &state).unwrap();
        assert_eq!(state["level"]["map"], game.world().map());
        assert!(answered(&mut game, 2).is_none(), "answered once");
    }
}

// spec AGPLAY-2.3: with no level running the digest says so and nothing more
#[test]
fn with_no_level_the_digest_says_no_level() {
    let (mut game, _session) = game_with("");
    game.server = Server::Inactive;
    assert!(matches!(
        game.call(&Id::Number(3), "state", &json!({})),
        Answer::Later
    ));
    let state = answered(&mut game, 3).unwrap();
    check_schema("state.result", &state).unwrap();
    assert_eq!(state, json!({ "level": null, "player": "no_level" }));
}

// spec AGPLAY-2.2: an advance's answer holds the digest after its last frame
#[test]
fn an_advance_answers_with_the_digest() {
    let (mut game, _session) = game_with("");
    assert!(matches!(advance(&mut game, 5, 1), Answer::Later));
    game.frame(1.0 / 72.0);
    let ended = answered(&mut game, 5).unwrap();
    check_schema("advance.result", &ended).unwrap();
    assert_eq!(ended["state"]["level"]["time"], ended["time"]);
}

// spec AGPLAY-2.2: with progs that do not read an advance is answered with its frames and end
// and no digest, and a `state` with -32603
#[test]
fn with_progs_that_do_not_read_an_advance_keeps_its_end() {
    let (mut game, _session) = game_with("");
    assert!(matches!(advance(&mut game, 5, 1), Answer::Later));
    game.frame(1.0 / 72.0);
    assert!(matches!(
        game.call(&Id::Number(6), "state", &json!({})),
        Answer::Later
    ));
    game.progs.clear();
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    let responses = game.take_responses();
    let outcome = |id: i64| {
        responses
            .iter()
            .find(|(answered, _)| *answered == Id::Number(id))
            .map(|(_, outcome)| outcome.clone())
            .unwrap()
    };
    let ended = outcome(5).unwrap();
    check_schema("advance.result", &ended).unwrap();
    assert_eq!(ended["frames"], 1);
    assert_eq!(ended["end"], "done");
    assert!(ended.get("state").is_none());
    assert_eq!(outcome(6).unwrap_err().code, ErrorCode::InternalError);
}

/// A `checkpoint` or `restore` of `name` asked of `game` directly.
fn ask(game: &mut Game, id: i64, method: &str, name: &str) -> Answer {
    game.call(&Id::Number(id), method, &json!({ "name": name }))
}

/// The error `answer` refused at once with.
fn refusal(answer: Answer) -> ErrorCode {
    let Answer::Now(Err(error)) = answer else {
        panic!("not refused at once");
    };
    error.code
}

/// The host's half of a game whose client plays a demo (CLIENT-10.6).
struct Demo(Client);

impl PlayerSide for Demo {
    fn client(&self) -> &Client {
        &self.0
    }

    fn plays_demo(&self) -> bool {
        true
    }

    fn copy(&self) -> PlayerCopy {
        self.0.copy()
    }

    fn put_back(&mut self, copy: PlayerCopy) {
        self.0.put_back(copy);
    }
}

// spec AGPLAY-3.5, AGPLAY-3.8: a name missing, empty or longer than 64 bytes, a copy asked for
// while an advance runs, with no level, and a 33rd name are refused with -32602, a frame
// stopped at a statement with -32008; a name kept before may be kept again
#[test]
fn a_checkpoint_that_cannot_be_made_is_refused() {
    let (mut game, _session) = game_with("");
    for params in [
        json!({}),
        json!({ "name": "" }),
        json!({ "name": "n".repeat(65) }),
    ] {
        let answer = game.call(&Id::Number(1), "checkpoint", &params);
        assert_eq!(refusal(answer), ErrorCode::InvalidParams, "{params}");
    }
    assert!(matches!(
        ask(&mut game, 2, "checkpoint", &"n".repeat(64)),
        Answer::Later
    ));
    for n in 0..31 {
        assert!(matches!(
            ask(&mut game, 3, "checkpoint", &n.to_string()),
            Answer::Later
        ));
    }
    assert_eq!(
        refusal(ask(&mut game, 3, "checkpoint", "queued too many")),
        ErrorCode::InvalidParams,
        "the copies asked for and not yet made count"
    );
    assert!(
        matches!(ask(&mut game, 3, "checkpoint", "0"), Answer::Later),
        "a name asked for already is kept again in its place"
    );
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    for (_, outcome) in game.take_responses() {
        check_schema("checkpoint.result", &outcome.unwrap()).unwrap();
    }
    assert_eq!(
        refusal(ask(&mut game, 4, "checkpoint", "one too many")),
        ErrorCode::InvalidParams
    );
    assert!(matches!(
        ask(&mut game, 5, "checkpoint", "0"),
        Answer::Later
    ));
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    game.take_responses();

    assert!(matches!(advance(&mut game, 6, 2), Answer::Later));
    for method in ["checkpoint", "restore"] {
        assert_eq!(
            refusal(ask(&mut game, 7, method, "0")),
            ErrorCode::InvalidParams,
            "{method} under an advance"
        );
    }

    let (mut stopped, _) = game_with("");
    stopped.call(&Id::Number(8), "pause", &json!({}));
    stopped.call(&Id::Number(9), "step", &json!({ "kind": "statement" }));
    assert_eq!(
        refusal(ask(&mut stopped, 10, "checkpoint", "a")),
        ErrorCode::StoppedInFrame
    );

    let (mut idle, _) = game_with("");
    idle.shut_down_server();
    assert_eq!(
        refusal(ask(&mut idle, 11, "checkpoint", "a")),
        ErrorCode::InvalidParams
    );
}

// spec AGPLAY-3.6, AGPLAY-3.8: a name no copy is kept under is refused with -32602, one asked
// for before in the same frames is put back after it is made, and a demo playing refuses both
#[test]
fn a_restore_needs_a_copy_kept_under_its_name() {
    let (mut game, _session) = game_with("");
    assert_eq!(
        refusal(ask(&mut game, 1, "restore", "nowhere")),
        ErrorCode::InvalidParams
    );
    assert!(matches!(
        ask(&mut game, 2, "checkpoint", "here"),
        Answer::Later
    ));
    assert!(matches!(
        ask(&mut game, 3, "restore", "here"),
        Answer::Later
    ));
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    let responses = game.take_responses();
    assert_eq!(responses.len(), 2);
    for (_, outcome) in &responses {
        assert!(outcome.is_ok(), "{outcome:?}");
    }
    check_schema("restore.result", responses[1].1.as_ref().unwrap()).unwrap();
    assert!(game.paused(), "a restore leaves the game paused");

    assert!(matches!(
        ask(&mut game, 4, "checkpoint", "demo"),
        Answer::Later
    ));
    assert!(matches!(
        ask(&mut game, 5, "restore", "here"),
        Answer::Later
    ));
    game.answer_play(&mut Demo(Client::new(MissionPacks::Standard)));
    for (_, outcome) in game.take_responses() {
        assert_eq!(outcome.unwrap_err().code, ErrorCode::InvalidParams);
    }
    assert_eq!(
        refusal(ask(&mut game, 6, "restore", "demo")),
        ErrorCode::InvalidParams,
        "the copy a demo refused was not kept"
    );
}

// spec AGPLAY-3.6: a restore puts back the world as it was kept, an edict spawned after it
// gone, and drops the edits held for the world that ran
#[test]
fn a_restore_puts_the_world_back() {
    let (mut game, _session) = game_with("");
    assert!(matches!(
        ask(&mut game, 1, "checkpoint", "before"),
        Answer::Later
    ));
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    game.take_responses();
    let Answer::Now(Ok(spawned)) = game.call(
        &Id::Number(2),
        "entity/spawn",
        &json!({ "classname": "item_crate" }),
    ) else {
        panic!("the crate spawns");
    };
    let edict = usize::try_from(spawned["edict"].as_u64().unwrap()).unwrap();
    assert!(game.world().in_use(edict));
    game.call(&Id::Number(3), "pause", &json!({}));
    let set = json!({ "edict": edict, "field": "count", "value": { "type": "float", "value": 7 } });
    assert!(matches!(
        game.call(&Id::Number(4), "field/set", &set),
        Answer::Now(Ok(_))
    ));
    assert!(!game.held.is_empty(), "the edit is held while paused");
    assert!(matches!(
        ask(&mut game, 5, "restore", "before"),
        Answer::Later
    ));
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    game.take_responses();
    assert!(!game.world().in_use(edict), "the spawned edict is gone");
    assert!(game.held.is_empty(), "the held edit is dropped");
}

// spec AGPLAY-3.7, AGPLAY-3.8: what refuses a copy is checked again when it is made or put back:
// a frame stopped at a statement since it was asked refuses each with -32008
#[test]
fn a_copy_is_refused_when_a_frame_stopped_since_it_was_asked() {
    let (mut game, _session) = game_with("");
    assert!(matches!(
        ask(&mut game, 1, "checkpoint", "kept"),
        Answer::Later
    ));
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    game.take_responses();
    assert!(matches!(
        ask(&mut game, 2, "checkpoint", "late"),
        Answer::Later
    ));
    assert!(matches!(
        ask(&mut game, 3, "restore", "kept"),
        Answer::Later
    ));
    game.call(&Id::Number(4), "pause", &json!({}));
    game.call(&Id::Number(5), "step", &json!({ "kind": "statement" }));
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    for (id, outcome) in game.take_responses() {
        assert_eq!(
            outcome.unwrap_err().code,
            ErrorCode::StoppedInFrame,
            "{id:?}"
        );
    }
}

// spec AGPLAY-3.8: an advance asked for while a checkpoint or a restore waits is refused with
// -32602, so frames never run under a copy being made or put back
#[test]
fn an_advance_waits_for_no_copy() {
    let (mut game, _session) = game_with("");
    assert!(matches!(
        ask(&mut game, 1, "checkpoint", "a"),
        Answer::Later
    ));
    assert_eq!(refusal(advance(&mut game, 2, 1)), ErrorCode::InvalidParams);
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    game.take_responses();
    assert!(matches!(ask(&mut game, 3, "restore", "a"), Answer::Later));
    assert_eq!(refusal(advance(&mut game, 4, 1)), ErrorCode::InvalidParams);
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    game.take_responses();
    assert!(matches!(advance(&mut game, 5, 1), Answer::Later));
}

// spec AGPLAY-3.6: the breakpoints stay as they were last set: one set after the copy was made
// still stops the frame once the copy is put back
#[test]
fn a_restore_keeps_the_breakpoints() {
    let dog = "{\n\"classname\" \"monster_dog\"\n\"origin\" \"0 0 40\"\n}\n";
    let (mut game, _session) = game_with(dog);
    assert!(matches!(
        ask(&mut game, 1, "checkpoint", "before"),
        Answer::Later
    ));
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    game.take_responses();
    let line = source_line("    self.health = 50;");
    let set = json!({ "file": "t.qc", "line": line });
    assert!(matches!(
        game.call(&Id::Number(2), "breakpoint/set", &set),
        Answer::Now(Ok(_))
    ));
    assert!(matches!(
        ask(&mut game, 3, "restore", "before"),
        Answer::Later
    ));
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    game.take_responses();
    game.take_events();
    game.call(&Id::Number(4), "resume", &json!({}));
    for _ in 0..5 {
        game.frame(0.1);
    }
    assert_eq!(events_named(&mut game, "breakpoint/hit").len(), 1);
}

// spec AGPLAY-4.17: goto with both a point and an edict, neither, an edict not in use, a point
// that is not three finite numbers or frames out of range is refused with -32602, with no
// level too, and while a frame is stopped at a statement with -32008; nothing runs
#[test]
fn a_walk_that_cannot_start_is_refused() {
    let (mut game, _session) = game_with("");
    for params in [
        json!({}),
        json!({ "point": [0, 0, 0], "edict": 1 }),
        json!({ "edict": 900 }),
        json!({ "edict": -1 }),
        json!({ "point": [0, 0] }),
        json!({ "point": [0, 0, "up"] }),
        json!({ "point": [1e39, 0, 0] }),
        json!({ "point": [0, 0, 0], "frames": 0 }),
        json!({ "point": [0, 0, 0], "frames": MOST_ADVANCE_FRAMES + 1 }),
        json!({ "point": [0, 0, 0], "frames": 1.5 }),
    ] {
        let answer = game.call(&Id::Number(1), "goto", &params);
        assert_eq!(refusal(answer), ErrorCode::InvalidParams, "{params}");
    }
    assert!(!game.paused(), "a refused walk does not pause the game");
    assert!(game.world_mut().take_client_commands().is_empty());

    let (mut stopped, _) = game_with("");
    stopped.call(&Id::Number(2), "pause", &json!({}));
    stopped.call(&Id::Number(3), "step", &json!({ "kind": "statement" }));
    let walk = stopped.call(&Id::Number(4), "goto", &json!({ "point": [0, 0, 0] }));
    assert_eq!(refusal(walk), ErrorCode::StoppedInFrame);

    let (mut idle, _) = game_with("");
    idle.shut_down_server();
    let walk = idle.call(&Id::Number(5), "goto", &json!({ "point": [0, 0, 0] }));
    assert_eq!(refusal(walk), ErrorCode::InvalidParams);
}

// spec AGPLAY-4.29: goto with wading neither through nor dry is refused with -32602 and nothing
// runs; through and dry are taken
#[test]
fn a_walk_wades_through_or_keeps_dry() {
    let (mut game, _session) = game_with("");
    for wading in [json!("swim"), json!(true), json!(1)] {
        let params = json!({ "point": [0, 0, 0], "wading": wading });
        let answer = game.call(&Id::Number(1), "goto", &params);
        assert_eq!(refusal(answer), ErrorCode::InvalidParams, "{params}");
    }
    assert!(!game.paused(), "a refused walk does not pause the game");
    for wading in ["through", "dry"] {
        let (mut game, _session) = game_with("");
        let params = json!({ "point": [0, 0, 0], "wading": wading });
        // With no map to make a graph of, a walk taken is answered with an internal error.
        let answer = game.call(&Id::Number(1), "goto", &params);
        assert_eq!(refusal(answer), ErrorCode::InternalError, "{params}");
    }
}

// spec AGPLAY-4.24: goto with foes neither stop nor pass is refused with -32602 and nothing runs;
// stop and pass are taken
#[test]
fn a_walk_stops_at_foes_or_passes_them() {
    let (mut game, _session) = game_with("");
    for foes in [json!("fight"), json!(true), json!(1)] {
        let params = json!({ "point": [0, 0, 0], "foes": foes });
        let answer = game.call(&Id::Number(1), "goto", &params);
        assert_eq!(refusal(answer), ErrorCode::InvalidParams, "{params}");
    }
    assert!(!game.paused(), "a refused walk does not pause the game");
    for foes in [json!("stop"), json!("pass"), Value::Null] {
        let (mut game, _session) = game_with("");
        let params = json!({ "point": [0, 0, 0], "foes": foes });
        // With no map to make a graph of, a walk taken is answered with an internal error.
        let answer = game.call(&Id::Number(1), "goto", &params);
        assert_eq!(refusal(answer), ErrorCode::InternalError, "{params}");
    }
}

// spec AGPLAY-4.31: a game with no map to make the bots' graph of answers goto with -32603
#[test]
fn a_walk_with_no_graph_to_make_is_an_internal_error() {
    let (mut game, _session) = game_with("");
    let walk = game.call(&Id::Number(1), "goto", &json!({ "point": [0, 0, 0] }));
    assert_eq!(refusal(walk), ErrorCode::InternalError);
}

// spec AGPLAY-4.10: a walk that stops at a breakpoint runs nothing at the console in the stopped
// frame; its buttons are let go once the frame has ended
#[test]
fn a_walk_stopped_at_a_breakpoint_lets_go_once_the_frame_ends() {
    let dog = "{\n\"classname\" \"monster_dog\"\n\"origin\" \"0 0 40\"\n}\n";
    let (mut game, mut session) = game_with(dog);
    call(
        &mut game,
        &mut session,
        "input",
        &json!({ "buttons": ["forward"] }),
    )
    .unwrap();
    game.world_mut().take_client_commands();
    let line = source_line("    self.health = 50;");
    let Answer::Now(Ok(set)) = game.call(
        &Id::Number(2),
        "breakpoint/set",
        &json!({ "file": "t.qc", "line": line }),
    ) else {
        panic!("the breakpoint was not set");
    };
    game.state = State::Paused;
    game.agent.advance = Some(Advance {
        id: Id::Number(9),
        asked: 100,
        ran: 0,
        checked: 0,
        until: Vec::new(),
        course: Course::Walk(Box::new(Walking::new(
            Vec3::ZERO,
            &[Vec3::new(512.0, 0.0, 24.0)],
            Goal::Point(Vec3::new(512.0, 0.0, 24.0)),
            Walk::default(),
        ))),
    });
    for _ in 0..10 {
        game.frame(1.0 / 72.0);
        if !game.advancing() {
            break;
        }
    }
    assert!(!game.advancing(), "the walk stopped at the breakpoint");
    assert_eq!(game.agent.let_go, LetGo::Owed);
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    assert_eq!(
        game.take_responses()[0].1.as_ref().unwrap()["end"],
        "breakpoint"
    );
    assert!(
        game.world_mut().take_client_commands().is_empty(),
        "nothing ran at the console in the stopped frame"
    );
    game.call(
        &Id::Number(3),
        "breakpoint/clear",
        &json!({ "id": set["id"] }),
    );
    game.call(&Id::Number(4), "step", &json!({ "kind": "out" }));
    game.answer_play(&mut Client::new(MissionPacks::Standard));
    assert_eq!(game.agent.let_go, LetGo::Settled);
    assert_eq!(
        game.world_mut().take_client_commands(),
        [ClientCommand::Release(Button::Forward, None)]
    );
}

// spec BOT-4.8: a walk that a level's load ends leaves the next no plat called on the level before,
// whose time it was waited for by
#[test]
fn a_level_loaded_forgets_the_plat_called() {
    let (mut game, _) = game_with(CRATE);
    let body = game
        .with_progs(|game, progs| game.world.bodies(progs))
        .unwrap()
        .remove(0);
    let at = |origin: [f32; 3]| Body {
        origin: Vec3::from(origin),
        abs: Bounds::new(
            Vec3::new(origin[0] - 17.0, origin[1] - 17.0, origin[2] - 25.0),
            body.abs.maxs(),
        ),
        flags: 512.0,
        waterlevel: 0.0,
        velocity: Vec3::ZERO,
        ..body.clone()
    };
    let route = vec![
        Vec3::new(0.0, 0.0, 24.0),
        Vec3::new(160.0, 0.0, 24.0),
        Vec3::new(160.0, 0.0, 38.0),
        Vec3::new(160.0, 0.0, 338.0),
    ];
    let under = at([160.0, 0.0, 24.0]);
    let strides = |walk: &mut Walk, times: &[f64]| {
        walk.advance(&at([0.0, 0.0, 24.0]));
        walk.advance(&under);
        let mut last = None;
        for &time in times {
            walk.progress(time, &under);
            last = walk.stride(&under);
        }
        last
    };
    let mut called = Walk::new(route.clone());
    let clear = strides(&mut called, &[300.0, 300.4, 300.4, 300.4]);
    assert!(matches!(clear, Some(Stride::Run { .. })), "{clear:?}");
    game.agent.advance = Some(Advance {
        id: Id::Number(9),
        asked: 100,
        ran: 0,
        checked: 0,
        until: Vec::new(),
        course: Course::Walk(Box::new(Walking::new(
            Vec3::ZERO,
            &route,
            Goal::Point(route[3]),
            called,
        ))),
    });
    game.agent.level_loaded();
    game.end_advance(AdvanceEnd::Walked(WalkEnd::LevelChange));
    let before = std::mem::take(&mut game.agent.walked);
    let mut next = Walk::after(before, route, 1.0);
    let stands = strides(&mut next, &[1.0, 1.1, 1.2]);
    assert_eq!(stands, Some(Stride::Wait), "it calls the plat anew");
}

// spec AGPLAY-4.30: another compiled map numbers its brush models and edicts anew, so what opened
// the ways of the map before is forgotten with it
#[test]
fn another_compiled_map_forgets_what_opened_the_last() {
    let (mut game, _) = game_with("");
    game.agent.openings = Some(Openings::default());
    game.set_map_bsp(Vec::new());
    assert!(game.agent.openings.is_none());
}
