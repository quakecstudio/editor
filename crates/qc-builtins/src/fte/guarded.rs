// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/cvar.c, Cvar_FindVar

//! The engine's settings that a program may not set, or may not read (FTEBI-8.6).

/// `CVAR_NOTFROMSERVER`: only the player sets these.
const NOT_SET: &[&str] = &[
    "cfg_save_aliases",
    "cfg_save_all",
    "cfg_save_auto",
    "cfg_save_binds",
    "cfg_save_buttons",
    "cfg_save_infos",
    "cfg_save_name",
    "cl_aliasoverlap",
    "cl_allowDownload",
    "cl_crypt_rcon",
    "cl_download_csprogs",
    "cl_download_packages",
    "cl_download_redirection",
    "cl_downloads",
    "cl_voip_send",
    "cmd_gamecodelevel",
    "com_gamedirnativecode",
    "con_stayhidden",
    "ipautodump",
    "itburnsitburnsmakeitstop",
    "log_developer",
    "log_dir",
    "log_dosformat",
    "log_enable",
    "log_enable_players",
    "log_enable_rcon",
    "log_name",
    "log_name_players",
    "log_name_rcon",
    "log_readable",
    "log_rotate_files",
    "log_rotate_size",
    "log_timestamps",
    "net_ice_allowmdns",
    "net_ice_allowstun",
    "net_ice_allowturn",
    "net_ice_broker",
    "net_ice_debug",
    "net_ice_exchangeprivateips",
    "net_ice_relayonly",
    "net_ice_servers",
    "net_ice_usewebrtc",
    "pkg_autoupdate",
    "r_image_downloadsizelimit",
    "scr_allowsnap",
    "scr_sshot_prefix",
    "sv_logdir",
    "sv_progs",
    "sys_clocktype",
    "tls_ignorecertificateerrors",
    "tls_provider",
    "worker_count",
    "worker_sleeptime",
];

/// `sv_addon`: `addon0` to `addon15`, which only the player sets too.
const ADDON: &str = "addon";
const ADDONS: core::ops::Range<u8> = 0..16;

/// `CVAR_NOUNSAFEEXPAND`: no program learns what these are.
const NOT_READ: &[&str] = &[
    "cl_cdkey",
    "dpcompat_ignoremodificationtimes",
    "dtls_psk_hint",
    "dtls_psk_key",
    "dtls_psk_user",
    "fs_basepath",
    "fs_gamepath",
    "fs_homepath",
    "fs_packageprioritisation",
    "password",
    "pq_password",
    "rcon_address",
    "rcon_password",
    "spectator_password",
    "sv_sql_defaultdb",
    "sv_sql_driver",
    "sv_sql_host",
    "sv_sql_password",
    "sv_sql_username",
    "tls_ignorecertificateerrors",
];

/// `CVAR_NOSET`: nothing sets these once the engine has started.
const READ_ONLY: &[&str] = &[
    "fs_basepath",
    "fs_gamepath",
    "fs_homepath",
    "pkg_autoupdate",
    "pr_tempstringcount",
    "pr_tempstringsize",
    "tls_ignorecertificateerrors",
];

fn is_among(names: &[&str], name: &str) -> bool {
    names.iter().any(|known| known.eq_ignore_ascii_case(name))
}

/// Whether a program may not set the setting `name`.
pub(crate) fn is_only_players(name: &str) -> bool {
    let is_addon = || {
        let (word, number) = name.split_at_checked(ADDON.len()).unwrap_or_default();
        word.eq_ignore_ascii_case(ADDON)
            && ADDONS.into_iter().any(|addon| number == addon.to_string())
    };
    is_among(NOT_SET, name) || is_addon()
}

/// Whether nothing sets the setting `name`.
pub(crate) fn is_read_only(name: &str) -> bool {
    is_among(READ_ONLY, name)
}

/// Whether a program may not read the setting `name`.
pub(crate) fn is_secret(name: &str) -> bool {
    is_among(NOT_READ, name)
}

#[cfg(test)]
mod tests {
    use super::{is_only_players, is_read_only, is_secret};

    // spec FTEBI-8.6: names match in either case, and there are sixteen addons
    #[test]
    fn the_guarded_settings_are_known_by_name() {
        for name in ["log_dir", "LOG_DIR", "addon0", "Addon15"] {
            assert!(is_only_players(name), "{name}");
        }
        for name in ["", "addon", "addon16", "addon01", "sv_gravity", "password"] {
            assert!(!is_only_players(name), "{name}");
        }
        assert!(is_secret("Rcon_Password"));
        assert!(!is_secret("rcon"));
        let both = "tls_ignorecertificateerrors";
        assert!(is_secret(both) && is_only_players(both));
    }

    // spec FTEBI-8.7: the names of the settings that nothing sets, in either case
    #[test]
    fn the_read_only_settings_are_known_by_name() {
        for name in ["fs_gamepath", "PR_TempStringSize"] {
            assert!(is_read_only(name), "{name}");
        }
        for name in ["", "fs_game", "pr_tempstring"] {
            assert!(!is_read_only(name), "{name}");
        }
    }
}
