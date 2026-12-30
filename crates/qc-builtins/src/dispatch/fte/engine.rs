// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_strftime, PF_gettimed, PF_gettimef, PF_calltimeofday, PF_uri_get, PF_netaddress_resolve, PF_localcmd, PF_error, PF_break, PF_traceon, PF_traceoff, PF_isfunction, PF_callfunction
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_TimeOfDay
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/net_wins.c, NET_StringToAdr2, NET_AdrToString
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PR_FindFunc

//! The builtins that ask the engine for the time, run its commands and call the program's own
//! functions by name (FTEBI-14).

use qc_types::{Etype, Slot};
use qc_vm::RunError;
use qc_vm::convert::double_to_float;

use super::{Call, Outcome, to_run_error};
use crate::error::BuiltinError;
use crate::fte::{FteError, Function};
use crate::moment::{Moment, Zone};
use crate::userinfo::atoi;

/// `sizeof(result)` of `PF_strftime`.
const LONGEST_DATE: usize = 8192;
/// How many milliseconds are a second.
const MILLISECONDS: f64 = 1000.0;
/// `sizeof(date.str)`.
const LONGEST_TIME_OF_DAY: usize = 128;
/// The parameter of `timeofday` that is `date.str`.
const TIME_OF_DAY_TEXT: u16 = 6;
/// The name of the server that the game itself runs.
const LOOPBACK: &[u8] = b"QLoopBack";

impl Call<'_, '_, '_> {
    /// Answers the functions of this module that run nothing of the program's.
    pub(super) fn engine_calls(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Strftime => self.strftime(),
            Function::Gettimed => self.gettimed(),
            Function::Gettimef => self.gettimef(),
            Function::UriGet => self.uri_get(),
            Function::NetaddressResolve => self.netaddress_resolve(),
            Function::Localcmd => self.localcmd(),
            Function::Error => self.error(),
            Function::Break => self.break_statement(),
            // FTEBI-14.6: FTE prints nothing of the trace without a debugger.
            Function::Traceon => {
                self.context.machine().set_tracing(true);
                Ok(())
            }
            Function::Traceoff => {
                self.context.machine().set_tracing(false);
                Ok(())
            }
            Function::Isfunction => self.isfunction(),
            _ => return None,
        })
    }

    /// Answers the functions of this module that run one of the program's.
    pub(super) fn program_calls(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Calltimeofday => self.calltimeofday(),
            Function::Callfunction => self.callfunction(),
            _ => return None,
        })
    }

    fn now(&mut self) -> Moment {
        let system = self.engine().fte.host.system();
        let time = system.now();
        Moment {
            time,
            zone: system.zone(time),
        }
    }

    fn strftime(&mut self) -> Outcome {
        let is_local = self.float(0)? != 0.0;
        let format = self.var_string(1)?;
        let mut now = self.now();
        if !is_local {
            now.zone = Zone::default();
        }
        self.return_string(now.strftime(&format, LONGEST_DATE))
    }

    /// The time by the clock `timer` (FTEBI-14.2).
    fn time_by(&mut self, timer: i32) -> f64 {
        match timer {
            1 => f64::from(self.engine().fte.host.system().milliseconds()) / MILLISECONDS,
            _ => self.engine().fte.realtime,
        }
    }

    fn gettimed(&mut self) -> Outcome {
        let timer = if self.argc() > 0 { self.int(0)? } else { 0 };
        let [a, b, c, d, e, f, g, h] = self.time_by(timer).to_le_bytes();
        let low = Slot::from_i32(i32::from_le_bytes([a, b, c, d]));
        let high = Slot::from_i32(i32::from_le_bytes([e, f, g, h]));
        self.return_slots([low, high, Slot::ZERO])
    }

    fn gettimef(&mut self) -> Outcome {
        let timer = self.whole_or(0, 0)?;
        let time = self.time_by(timer);
        self.return_float(double_to_float(time))
    }

    /// FTEBI-14.4: no program of ours makes a request.
    fn uri_get(&mut self) -> Outcome {
        let address = self.string(0)?;
        self.print(&[b"pr_enable_uriget: blocking \"", &*address, b"\"\n"].concat());
        self.return_float(0.0)
    }

    /// FTEBI-14.4: no program of ours asks for an address.
    fn netaddress_resolve(&mut self) -> Outcome {
        let name = self.string(0)?;
        let port = self.whole_or(1, 0)?;
        let port = match name.strip_prefix(LOOPBACK) {
            None if name == b"internalserver" => Some(0),
            None => None,
            Some([b':', port @ ..]) => Some(atoi(port)),
            Some(_) => Some(port),
        };
        let text = port.map(|port| {
            // `unsigned short port`.
            let [low, high, ..] = port.to_le_bytes();
            format!("QLoopBack:{}", u16::from_le_bytes([low, high])).into_bytes()
        });
        self.return_string(text.unwrap_or_default())
    }

    fn localcmd(&mut self) -> Outcome {
        let mut text = self.var_string(0)?;
        if self.setting("developer") >= 2.0 {
            self.print(&[b"localcmd: ", &*text, b"\n"].concat());
        }
        if text == b"host_framerate 0\n" {
            text = b"sv_mintic 0\n".to_vec();
        }
        // `Cbuf_AddText` drops a text that finds no room, and says so.
        if self.engine().append_command(&text).is_err() {
            self.print(b"Cbuf_AddText: overflow\n");
        }
        Ok(())
    }

    fn error(&mut self) -> Outcome {
        let text = self.var_string(0)?;
        self.print(&[&*text, b"\n"].concat());
        if self.setting("developer") != 0.0 {
            return self.break_statement();
        }
        self.fault(FteError::Program(
            String::from_utf8_lossy(&text).into_owned(),
        ))
    }

    fn break_statement(&mut self) -> Outcome {
        // FTE goes on with the functions that ran.
        self.warn("break statement\n");
        Ok(())
    }

    /// `PR_FindFunc`: what the program calls to run its function `name`. The global of that name may
    /// hold another function by now.
    fn function_named(&self, name: &[u8]) -> Option<i32> {
        let progs = self.context.progs();
        let mut functions = progs.functions().iter();
        // The first function is no function.
        let index = functions
            .position(|function| progs.string(function.s_name) == Some(name))
            .filter(|index| *index > 0)?;
        let global = progs.global_defs().iter().find(|def| {
            def.def_type().etype() == Some(Etype::Function)
                && progs.string(def.s_name) == Some(name)
        });
        match global {
            Some(global) => {
                let slot = i32::try_from(global.ofs).ok()?;
                let value = self.context.machine_view().global(slot).ok()?;
                Some(value.as_i32()).filter(|function| *function != 0)
            }
            None => i32::try_from(index).ok(),
        }
    }

    fn isfunction(&mut self) -> Outcome {
        let name = self.string(0)?;
        let is_one = self.function_named(&name).is_some();
        self.return_float(f32::from(u8::from(is_one)))
    }

    /// Runs the program's function `function`.
    fn run(&mut self, function: i32) -> Result<(), RunError> {
        self.context.execute_program(self.host, function)
    }

    fn callfunction(&mut self) -> Result<(), RunError> {
        let Some(last) = self.argc().checked_sub(1) else {
            let done = self.fault(FteError::Refused(
                "callfunction needs at least one argument\n",
            ));
            return self.ended(done);
        };
        let name = self.string(last);
        let name = self.ended(name)?;
        self.context.machine().set_argc(usize::from(last));
        match self.function_named(&name) {
            Some(function) => self.run(function),
            None => Ok(()),
        }
    }

    fn calltimeofday(&mut self) -> Result<(), RunError> {
        let Some(function) = self.function_named(b"timeofday") else {
            return Ok(());
        };
        let given = self.give_time_of_day();
        self.ended(given)?;
        self.run(function)
    }

    fn give_time_of_day(&mut self) -> Outcome {
        let now = self.now();
        let date = now.date();
        let text = now.strftime(b"%a %b %d, %H:%M:%S %Y", LONGEST_TIME_OF_DAY);
        let parts = [
            date.second(),
            date.minute(),
            date.hour(),
            date.day(),
            // C counts the months from 0.
            date.month().wrapping_sub(1),
        ];
        let parts = parts.map(i16::from).into_iter().chain([date.year()]);
        for (n, part) in (0..).zip(parts) {
            self.set_parm(n, Slot::from_f32(f32::from(part)))?;
        }
        let text = self.engine().strings.set_temp(text);
        self.set_parm(TIME_OF_DAY_TEXT, Slot::from_i32(text))
    }

    /// The error of a builtin as one of the program's run.
    fn ended<T>(&self, done: Result<T, BuiltinError>) -> Result<T, RunError> {
        done.map_err(|error| to_run_error(self.context, error))
    }
}
