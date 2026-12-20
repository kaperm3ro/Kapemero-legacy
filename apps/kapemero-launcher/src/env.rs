//! Child-process environment and the live `skip.txt` the engine re-reads while the game runs.

use std::collections::BTreeMap;
use std::path::Path;

use crate::config::{ANISO, LOCKED_FLAGS, LauncherConfig};
use crate::skips::{SKIP_CABLESHADOW, SKIP_DOF, SKIP_FARSHADOW, SKIP_FOGVOL};

/// The FrameGen multiplier written to `@fg=`: 1 pauses interpolation live, 2/3 interpolate.
pub fn live_fg(cfg: &LauncherConfig) -> u32 {
    match cfg.fg_mode_idx {
        1 => 2,
        2 => 3,
        _ => 1,
    }
}

pub fn build_live_skip_contents(cfg: &LauncherConfig) -> String {
    let mut out = String::from("# Kapemero live control (ScreenProbes and Clear passes are never listed)\n");
    out.push_str(&format!("@fg={}\n@fg_min_fps=0\n", live_fg(cfg)));
    out.push_str(&format!("@sharpen={:.2}\n@ambient={:.2}\n", cfg.sharpen, cfg.ambient));
    let lists: [(bool, &str, &[&str]); 4] = [
        (cfg.skip_cable_shadow, "skip_cableshadow", SKIP_CABLESHADOW),
        (cfg.skip_far_shadow, "skip_farshadow", SKIP_FARSHADOW),
        (cfg.skip_fog_vol, "skip_fogvol", SKIP_FOGVOL),
        (cfg.skip_dof, "skip_dof", SKIP_DOF),
    ];
    for (on, name, hashes) in lists {
        if on {
            out.push_str(&format!("# {name}\n"));
            for h in hashes {
                out.push_str(h);
                out.push('\n');
            }
        }
    }
    out
}

pub fn build_env_map(cfg: &LauncherConfig, skip_file: &Path) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    let mut put = |k: &str, v: String| {
        env.insert(k.to_owned(), v);
    };
    put("VICTORY_AUDIO_MMCSS", "1".into());
    put("VICTORY_DSTORAGE_LIBDEFLATE", "1".into());
    put("VICTORY_PIPELINE_LOWEST", "1".into());
    put("VICTORY_ROOT_SIGNATURE_CACHE", "1".into());
    put("VICTORY_OPT_VIEW_MIRROR", "1".into());
    put("VICTORY_OPT_LIST_REUSE", "1".into());
    put("VICTORY_OPT_RELEASE_HELD", "1".into());
    put("VICTORY_LISTS_PER_ALLOCATOR", "16".into());
    put("VICTORY_SEGMENT_TIGHT", "85".into());
    put("VICTORY_CARD_COMPARE_EVERY", "30".into());
    put("VICTORY_CARD_COMPARE_HOT_SPAN", "90".into());
    put("VICTORY_CARD_COMPARE_EVERY_AHEAD", "1".into());
    put("VICTORY_INDIRECT_SINGLE_FAST", "1".into());
    put("VICTORY_RESIDENCY", "1".into());
    put("VICTORY_RESIDENCY_PRIORITY", "1".into());
    put("VICTORY_DSTORAGE_INFLATE_CACHE_MB", "32".into());
    put("VICTORY_LOG", "info".into());

    put("VICTORY_OUTPUT", cfg.output().into());
    put("VICTORY_RENDER_SCALE", format!("{:.2}", cfg.render_scale));
    put("VICTORY_SHARPEN", format!("{:.2}", cfg.sharpen));
    put("VICTORY_ANISO", ANISO[cfg.aniso_idx.min(ANISO.len() - 1)].to_string());
    put("VICTORY_TEXTURE_DROP_MIPS", cfg.drop_mips.to_string());
    put("VICTORY_AMBIENT", format!("{:.2}", cfg.ambient));
    put("VICTORY_AMBIENT_FLOOR", format!("{:.2}", cfg.ambient_floor));
    put("VICTORY_FLOOR_GLOSS_FIX", u8::from(cfg.floor_gloss_fix).to_string());
    put("VICTORY_HALF_SHADOW", u8::from(cfg.half_shadow).to_string());
    put("VICTORY_MESH_VS", u8::from(cfg.mesh_vs).to_string());
    put("VICTORY_PRELUDE_BATCH", u8::from(cfg.prelude_batch).to_string());

    let fg = match cfg.fg_mode_idx {
        1 => "2",
        2 => "3",
        _ => "0",
    };
    put("VICTORY_IGPU_FG", fg.into());
    put("VICTORY_IGPU_FG_DEVICE", "same".into());
    put("VICTORY_IGPU_FG_MIN_FPS", "0".into());
    put("VICTORY_IGPU_FG_FLOW", if cfg.fg_flow_idx == 0 { "1" } else { "0" }.into());

    if !cfg.stream_cache_dir.trim().is_empty() {
        put("VICTORY_BCPACK_CACHE_DIR", cfg.stream_cache_dir.trim().to_owned());
    }
    put("VICTORY_SKIP_FILE", skip_file.to_string_lossy().into_owned());

    // Locked invariants go last so nothing above, in the saved file or in the parent environment, can override them.
    for (k, v, _) in LOCKED_FLAGS {
        put(k, v.into());
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Profile;

    #[test]
    fn locked_flags_always_win() {
        let mut c = LauncherConfig::default();
        c.apply_profile(Profile::MaxFps);
        let env = build_env_map(&c, Path::new(r"C:\x\skip.txt"));
        for (k, v, _) in LOCKED_FLAGS {
            assert_eq!(env[k], v, "{k}");
        }
        assert_eq!(env["VICTORY_RENDER_SCALE"], "0.58");
        assert_eq!(env["VICTORY_ANISO"], "2");
        assert_eq!(env["VICTORY_TEXTURE_DROP_MIPS"], "2");
        assert_eq!(env["VICTORY_IGPU_FG_DEVICE"], "same");
        assert_eq!(env["VICTORY_INDIRECT_SINGLE_FAST"], "1");
        assert_eq!(env["VICTORY_RESIDENCY"], "1");
        assert_eq!(env["VICTORY_RESIDENCY_PRIORITY"], "1");
        assert_eq!(env["VICTORY_DSTORAGE_INFLATE_CACHE_MB"], "32");
    }

    #[test]
    fn live_skip_has_controls_and_no_forbidden_passes() {
        let mut c = LauncherConfig::default();
        c.apply_profile(Profile::Equilibrado);
        c.fg_mode_idx = 2;
        let t = build_live_skip_contents(&c);
        assert!(t.contains("@fg=3") && t.contains("@fg_min_fps=0"));
        assert!(t.contains("@sharpen=0.45") && t.contains("@ambient=0.75"));
        assert!(t.contains("7eefb872d56bb1d8") && t.contains("0275bde6a28e48ad"));
        assert!(!t.contains("04be1ad677ff1627"), "fogvol must stay off in Equilibrado");
        assert!(t.lines().filter(|l| !l.trim_start().starts_with('#')).all(|l| !l.to_lowercase().contains("probe")));
        c.fg_mode_idx = 0;
        assert!(build_live_skip_contents(&c).contains("@fg=1"));
    }
}
