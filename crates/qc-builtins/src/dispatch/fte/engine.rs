// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_strftime, PF_gettimed, PF_gettimef, PF_calltimeofday, PF_uri_get, PF_netaddress_resolve, PF_localcmd, PF_error, PF_break, PF_traceon, PF_traceoff
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_h2dprintf, PF_h2dprintv
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_TimeOfDay
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/net_wins.c, NET_StringToAdr2, NET_AdrToString

//! The builtins that ask the engine for the time and run its commands (FTEBI-14).

use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::double_to_float;

use super::{Call, Outcome};
use crate::fte::{FteError, Function};
use crate::moment::{Moment, Zone};
use crate::printf::general;
use crate::userinfo::atoi;

/// `sizeof(result)` of `PF_strftime`.
const LONGEST_DATE: usize = 8192;
/// How many milliseconds are a second.
const MILLISECONDS: f64 = 1000.0;
/// `sizeof(date.str)`.
const LONGEST_TIME_OF_DAY: usize = 128;
/// The parameter of `timeofday` that is `date.str`.
const TIME_OF_DAY_TEXT: u16 = 6;
/// `sizeof(printable)` of Hexen II's `dprintf`, less its end.
const LONGEST_H2_PRINT: usize = 2047;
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
            Function::H2dprintf => self.h2dprintf(),
            Function::H2dprintv => self.h2dprintv(),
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
            // FTEBI-14.7
            Function::Ignore | Function::JsRunScript => self.return_int(0),
            _ => return None,
        })
    }

    /// Answers the functions of this module that run one of the program's.
    pub(super) fn time_calls(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Calltimeofday => self.calltimeofday(),
            _ => return None,
        })
    }

    /// `PF_h2dprintf`: a print for a developer, with a number in it.
    fn h2dprintf(&mut self) -> Outcome {
        let number = self.float(1)?;
        self.print_with(&general(f64::from(number)))
    }

    /// `PF_h2dprintv`: the same with a vector.
    fn h2dprintv(&mut self) -> Outcome {
        let [x, y, z] = self.vector(1)?.map(|part| general(f64::from(part)));
        self.print_with(&format!("'{x} {y} {z}'"))
    }

    /// Prints the first parameter with `value` where it has `%s`.
    fn print_with(&mut self, value: &str) -> Outcome {
        let format = self.string(0)?;
        let mut rest = format.get(..LONGEST_H2_PRINT).unwrap_or(&format);
        let mut printed = Vec::new();
        while let Some(at) = rest.windows(2).position(|pair| pair == b"%s") {
            let (before, after) = rest.split_at(at);
            printed.extend_from_slice(before);
            // `sizeof(printable)`, less the directive that goes and the end.
            let length = printed.len().saturating_add(after.len());
            if length.saturating_add(value.len()) > LONGEST_H2_PRINT.saturating_add(1) {
                rest = after;
                break;
            }
            printed.extend_from_slice(value.as_bytes());
            rest = after.get(2..).unwrap_or_default();
        }
        printed.extend_from_slice(rest);
        self.developer_print(&printed);
        Ok(())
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
}
