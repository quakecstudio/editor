// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2016      Spike
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from Novum/vkQuake@27789d7333a46674474d871137bb71e056719628: Quake/pr_ext.c, PF_tracebox, PF_multicast, PF_multicast_internal, SV_Multicast
// Ported from Novum/vkQuake@27789d7333a46674474d871137bb71e056719628: Quake/cl_main.c, SV_UpdateInfo

//! The builtins that vkQuake adds to Quake's and that need the server: a box traced through the
//! map, a message sent to some of the clients, and the clients' names and colours (BUILTIN-18.48
//! to BUILTIN-18.51). `qc-builtins` answers vkQuake's others.

use qc_builtins::engine_state::{BuiltinSet, Delivery, Multicast, Receivers};
use qc_vm::convert::float_to_int;
use qc_vm::{Builtins as _, Context, RunError};
use qs_units::Vec3;

use crate::builtins::{MULTICAST, PARM0, PARM1, PARM2, PARM3, PARM4, PARM5};
use crate::clients::ClientId;
use crate::collision::MoveKind;
use crate::messages::{BIT_MASK, BYTE_SHIFT};
use crate::protocol::{SVC_UPDATECOLORS, SVC_UPDATENAME};
use crate::server::{Server, ServerCall};

/// `infokey`, `tracebox`, `forceinfokey` and `clientcommand` by number.
const INFOKEY: u32 = 80;
const TRACEBOX: u32 = 90;
const FORCEINFOKEY: u32 = 213;
const CLIENTCOMMAND: u32 = 440;
/// `dropclient` and `spawnclient` (BUILTIN-18.46, BUILTIN-18.45).
const DROPCLIENT: u32 = 453;
const SPAWNCLIENT: u32 = 454;

impl Server {
    /// Whether the program's engine is vkQuake, which adds these builtins and its bots'
    /// (BUILTIN-18.45).
    pub(crate) fn runs_vkquakes_builtins(&self) -> bool {
        match BuiltinSet::from(self.builtins.engine().profile) {
            BuiltinSet::VkQuake => true,
            BuiltinSet::Id | BuiltinSet::QuakeWorld | BuiltinSet::Hexen2 => false,
        }
    }

    /// vkQuake's builtin `number` when the server has a part in it; `None` for the others.
    pub(crate) fn vkquake_call(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Option<Result<(), RunError>> {
        if !self.runs_vkquakes_builtins() {
            return None;
        }
        self.count_messages();
        match number {
            TRACEBOX => Some(ServerCall::in_builtin(context, self).tracebox()),
            MULTICAST => Some(self.multicast_vkquake(context)),
            INFOKEY | FORCEINFOKEY | CLIENTCOMMAND => Some(self.client_info(number, context)),
            // The bot builtins act on the world's slots.
            SPAWNCLIENT => Some(ServerCall::in_builtin(context, self).spawn_client()),
            DROPCLIENT => Some(ServerCall::in_builtin(context, self).drop_client_builtin()),
            _ => None,
        }
    }

    /// Sets the counts `qc-builtins` checks a write against to what the messages hold, which the
    /// server also writes to and whose coordinates its protocol may send in fewer bytes
    /// (BUILTIN-18.47).
    fn count_messages(&mut self) {
        let messages = &self.messages;
        let buffers = &mut self.builtins.engine_mut().buffers;
        buffers.unreliable = messages.datagram.len();
        buffers.reliable = messages.reliable_datagram.len();
        buffers.signon = messages.signon.len();
        buffers.multicast = messages.multicast.len();
    }

    /// `multicast(org, to)`: `qc-builtins` checks the call and counts what it writes to the
    /// server's own messages, then the buffer goes to the clients.
    fn multicast_vkquake(&mut self, context: &mut Context<'_, '_>) -> Result<(), RunError> {
        self.builtins.call(MULTICAST, context)?;
        ServerCall::in_builtin(context, self).sv_multicast();
        Ok(())
    }

    /// A builtin that reads or sets a client's info (BUILTIN-18.50): `qc-builtins` has the
    /// server's names, colours and pings when it runs, and what it changed is the server's and
    /// its clients' after.
    fn client_info(&mut self, number: u32, context: &mut Context<'_, '_>) -> Result<(), RunError> {
        let infos = &mut self.builtins.engine_mut().clients;
        for (id, slot) in self.clients.iter() {
            infos.get_mut(id.info_slot()).set_played(
                &slot.name,
                u8::try_from(slot.colors).unwrap_or(0),
                slot.average_ping(),
            );
        }
        self.builtins.call(number, context)?;
        for id in self.clients.max().ids() {
            self.take_client_info(id);
        }
        Ok(())
    }

    /// Client `id`'s name and colours as its info has them now, and `SV_UpdateInfo`'s
    /// `svc_updatename` or `svc_updatecolors` to every active client when it changed.
    fn take_client_info(&mut self, id: ClientId) {
        let info = self.builtins.engine().clients.get(id.info_slot());
        let (name, colors) = (info.name(), i32::from(info.colors()));
        let Some(slot) = self.clients.get_mut(id) else {
            return;
        };
        let renamed = slot.name != name;
        let recoloured = slot.colors != colors;
        slot.name = name.to_vec();
        slot.colors = colors;
        for client in self.clients.iter_mut().filter(|client| client.is_active()) {
            if renamed {
                client.message.write_byte(SVC_UPDATENAME);
                client.message.write_byte(id.byte());
                client.message.write_string(name);
            }
            if recoloured {
                client.message.write_byte(SVC_UPDATECOLORS);
                client.message.write_byte(id.byte());
                client.message.write_byte(colors);
            }
        }
    }
}

impl ServerCall<'_, '_, '_> {
    /// `PF_tracebox` (BUILTIN-18.51): the box traced as `traceline` traces a point, a start or
    /// an end with a NaN in it taken as 0 0 0, into the trace globals.
    fn tracebox(&mut self) -> Result<(), RunError> {
        for end in [PARM0, PARM3] {
            if self.vm.parm_vector(end).iter().any(|c| c.is_nan()) {
                self.vm.set_parm_vector(end, Vec3::ZERO);
            }
        }
        let [v1, mins, maxs, v2] =
            [PARM0, PARM1, PARM2, PARM3].map(|parm| Vec3::from(self.vm.parm_vector(parm)));
        let kind = MoveKind::from_int(float_to_int(self.vm.parm_float(PARM4)), self.game());
        let pass = self.vm.parm_edict(PARM5)?;
        let trace = self.trace((v1, mins, maxs, v2), kind, pass)?;
        self.set_trace_globals(&trace);
        Ok(())
    }

    /// `SV_Multicast` (BUILTIN-18.48): the multicast buffer to the clients the call names,
    /// then emptied.
    fn sv_multicast(&mut self) {
        let origin = Vec3::from(self.vm.parm_vector(PARM0));
        let to = float_to_int(self.vm.parm_float(PARM1));
        let held = self.server.messages.multicast.take();
        let Some(multicast) = Multicast::from_number(to) else {
            return;
        };
        if multicast == Multicast::Init {
            self.server.messages.signon.write_bytes(&held);
        }
        if multicast == Multicast::Init && !self.server.builtins.engine().server_active {
            return;
        }
        let (receivers, delivery) = multicast.delivery();
        let targets: Vec<ClientId> = match receivers {
            Receivers::All => {
                let messages = &mut self.server.messages;
                match delivery {
                    Delivery::Datagram => messages.datagram.write_bytes(&held),
                    Delivery::Reliable => messages.reliable_datagram.write_bytes(&held),
                }
                return;
            }
            Receivers::One => ClientId::of_edict(self.edict_of(self.global("msg_entity").as_i32()))
                .into_iter()
                .collect(),
            Receivers::Pvs => self.clients_seen_from(origin),
        };
        for id in targets {
            if let Some(client) = self
                .server
                .clients
                .get_mut(id)
                .filter(|client| client.is_active())
            {
                match delivery {
                    Delivery::Datagram => client.datagram.write_bytes(&held),
                    Delivery::Reliable => client.message.write_bytes(&held),
                }
            }
        }
    }

    /// The clients in a leaf that the leaf of `origin` can see, or in leaf 0.
    fn clients_seen_from(&self, origin: Vec3) -> Vec<ClientId> {
        let vis = &self.server.messages.vis;
        let row = vis
            .point_in_leaf(origin)
            .and_then(|leaf| vis.leaf_row(leaf))
            .unwrap_or_default();
        self.server
            .clients
            .max()
            .ids()
            .filter(|id| {
                // `cluster--; // pvs is 1-based, leaf 0 is discarded.`
                vis.point_in_leaf(self.vector(id.edict(), "origin"))
                    .and_then(|leaf| leaf.checked_sub(1))
                    .is_none_or(|cluster| {
                        row.get(cluster >> BYTE_SHIFT)
                            .is_some_and(|byte| byte & (1 << (cluster & BIT_MASK)) != 0)
                    })
            })
            .collect()
    }
}
