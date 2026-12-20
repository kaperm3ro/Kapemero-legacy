//! `victory`: the command-line front end.
//!
//! Every command reads the user's own files and writes only to stdout or to
//! the user's cache directory (outside the repository).

mod agility;
mod audio_mix;
mod census;
mod inspect;
#[cfg(all(windows, feature = "diagnostics"))]
mod replay;
mod run;
mod shader;
mod translate;
#[cfg(windows)]
mod warm;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};

// Global allocator (MIT, Microsoft mimalloc; Sandy Bridge safe, no malloc override).
// Reduces multi-thread heap contention on 4C/8T and DDR3 fragmentation on 16 GB hosts.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Parser)]
#[command(
    name = "victory",
    version,
    about = "Run an Xbox Series title natively on Windows"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)]
enum Command {
    /// Summarise one PE image: headers, sections, imports, TLS, build id.
    Inspect {
        file: PathBuf,
        /// List every imported function.
        #[arg(long)]
        imports: bool,
        /// List every exported function.
        #[arg(long)]
        exports: bool,
    },
    /// Aggregate the imports of every PE image under the given paths and
    /// show which ones our runtime covers. Defaults to the configured
    /// game and test-title directories.
    Census {
        paths: Vec<PathBuf>,
        /// Do not count host pass-through as covered.
        #[arg(long)]
        strict: bool,
        /// List every missing `dll!function`, most used first.
        #[arg(long)]
        missing: bool,
    },
    /// List the `dll!export` pairs an import library describes.
    LibExports {
        lib: PathBuf,
        /// List every export, not just per-DLL counts.
        #[arg(long)]
        list: bool,
    },
    /// Find shader containers in files or directories (also inside engine
    /// archives, if uncompressed) and report their layout.
    ShaderInfo {
        paths: Vec<PathBuf>,
        /// Print one line per container found and show why paths were skipped.
        #[arg(short, long)]
        verbose: bool,
        /// Also list the decoded native instructions (implies --verbose).
        #[arg(long)]
        disasm: bool,
    },
    /// Run every shader found (containers, SGD5 files) through the
    /// translator and report what it cannot handle yet.
    ///
    /// VICTORY_HOST_WAVE overrides the host wave width, including with --warm.
    /// VICTORY_HOST_MAX_WAVE is a compatibility alias. When both values are
    /// valid, VICTORY_HOST_WAVE takes precedence. Zero means unknown width.
    /// For ordinary translation, VICTORY_HOST_RDNA=1 selects RDNA float settings.
    Translate {
        paths: Vec<PathBuf>,
        /// Check emitted DXIL with dxil.dll's validator (`VICTORY_DXIL`,
        /// else the newest Windows SDK's).
        #[arg(long)]
        validate: bool,
        /// Also create a host D3D12 pipeline for each emitted shader.
        #[arg(long)]
        pipelines: bool,
        /// Print one line per program and outcome.
        #[arg(long)]
        list: bool,
        /// Worker threads (default: every logical core).
        #[arg(long)]
        jobs: Option<usize>,
        /// Warm the run's shader cache: a file of shader hashes (the 16
        /// hex digits a run's log names a shader by, anywhere in a line);
        /// the containers with those hashes are translated into the
        /// cache and nothing else is done. Set `VICTORY_HOST_WAVE` and
        /// `VICTORY_VIEW_LIMIT` to what the run's log says of the host.
        #[arg(long)]
        warm: Option<PathBuf>,
    },
    /// Translate every shader found (as `translate` finds them) into the
    /// shader cache, so that no run has to: a few minutes, once per version
    /// of the translator. Translations an earlier build of the same version
    /// cached are made again, and those that came out different counted.
    /// In diagnostics builds, VICTORY_LOG=debug shows skipped paths.
    Shaders {
        paths: Vec<PathBuf>,
        /// Worker threads (default: every logical core).
        #[arg(long)]
        jobs: Option<usize>,
        /// Also write every shader that does not translate to this file,
        /// one line each: hash, where it was found, why.
        #[arg(long)]
        list: Option<PathBuf>,
    },
    /// Make the host pipelines of every pipeline the title ever created
    /// (runs with `VICTORY_PIPELINE_BOOK=1` write them down), so that the
    /// driver's cache on disk has them before a run needs one: once per change
    /// of the translator or the driver. Goes on where it was stopped.
    #[cfg(windows)]
    Warm {
        /// Processes at once (default: two thirds of the logical cores).
        #[arg(long)]
        jobs: Option<usize>,
        /// At most this many pipelines.
        #[arg(long)]
        limit: Option<usize>,
        /// Those made before too.
        #[arg(long)]
        again: bool,
        /// Only the pipelines earlier runs drew with.
        #[arg(long)]
        used: bool,
        /// (What the processes it starts are given.)
        #[arg(long, hide = true)]
        these: Option<String>,
    },
    /// Prepare, map and bind a title executable; with --execute, run it.
    Run {
        exe: PathBuf,
        /// What unimplemented imports do when called.
        #[arg(long, value_enum, default_value_t = Unimplemented::Trap)]
        unimplemented: Unimplemented,
        /// Disable host pass-through (everything must be implemented by us).
        #[arg(long)]
        strict: bool,
        /// Actually start the title. Without it, stop after binding.
        #[arg(long)]
        execute: bool,
        /// The console model the title sees (device type, memory).
        #[arg(long, value_enum, default_value_t = Console::SeriesX)]
        console: Console,
        /// Hardware compatibility preset (e.g. kapemero-legacy for Sandy Bridge + Polaris 8GB + 16GB DDR3).
        #[arg(long, value_enum)]
        preset: Option<Preset>,
        /// Arguments for the title, after `--` (it reads the whole command
        /// line; a title that relaunches itself passes some).
        #[arg(last = true)]
        title_args: Vec<String>,
    },
    /// Run a captured frame's GPU work again (diagnostics builds; see
    /// docs/replay.md).
    #[cfg(all(windows, feature = "diagnostics"))]
    Replay(replay::Replay),
    /// Show the resolved configuration and check it.
    Config,
}

#[derive(Clone, Copy, ValueEnum)]
enum Unimplemented {
    Trap,
    Zero,
}

#[derive(Clone, Copy, ValueEnum)]
enum Console {
    SeriesX,
    SeriesS,
}

#[derive(Clone, Copy, ValueEnum)]
enum Preset {
    KapemeroLegacy,
}

fn apply_preset(preset: Preset) {
    match preset {
        Preset::KapemeroLegacy => {
            let defaults: &[(&str, &str)] = &[
                ("VICTORY_SKIP_CPU_CHECK", "1"),
                ("VICTORY_SANDYBRIDGE_BRIDGE", "1"),
                ("VICTORY_SANDYBRIDGE_CAVE", "1"),
                ("VICTORY_PROCESS_PRIORITY", "normal"),
                ("VICTORY_TITLE_WATCHDOG", "0"),
                ("VICTORY_DSTORAGE_HDD_SERIALIZE", "auto"),
                ("VICTORY_DSTORAGE_WORKERS", "4"),
                ("VICTORY_DSTORAGE_FILE_READS", "2"),
                ("VICTORY_HDD_ELEVATOR", "1"),
                ("VICTORY_HDD_SLAB_MB", "128"),
                ("VICTORY_BCPACK_CACHE", "1"),
                ("VICTORY_BCPACK_CACHE_MB", "24576"),
                ("VICTORY_OUTPUT", "1280x720"),
                ("VICTORY_RENDER_SCALE", "0.67"),
                ("VICTORY_UPSCALER", "6"),
                ("VICTORY_VRAM_BUDGET_MB", "6656"),
                ("VICTORY_TEXTURE_DROP_MIPS", "1"),
                ("VICTORY_HALF_SHADOW", "1"),
                ("VICTORY_SKIP_STRAND_HAIR", "0"),
                ("VICTORY_SKIP_WC_LAND", "1"),
                ("VICTORY_LASTING_PIPEWAIT", "1"),
                ("VICTORY_LASTING_WAIT_MS", "10000"),
                ("VICTORY_NONLASTING_WAIT_MS", "24"),
                ("VICTORY_SCREEN_WAIT_MS", "500"),
                ("VICTORY_PIPELINE_WORKERS", "4"),
                ("VICTORY_PIPELINE_LOWEST", "1"),
                ("VICTORY_PIPELINE_BOOK", "1"),
                ("VICTORY_STREAM_LOW", "0"),
                ("VICTORY_AMBIENT", "0.75"),
                ("VICTORY_AMBIENT_FLOOR", "0.12"),
                ("VICTORY_AMBIENT_AIR", "1.0"),
                ("VICTORY_AMBIENT_FAST", "1"),
                ("VICTORY_FLOOR_GLOSS_FIX", "1"),
                ("VICTORY_TITLE_HIGHEST", "-1"),
                ("VICTORY_FILL_TITLE", "1"),
                ("VICTORY_DENORMALS", "1"),
                ("VICTORY_PRIORITY_BOOST", "1"),
                ("VICTORY_VIEW_CACHE_FINE", "1"),
                ("VICTORY_TEX_HASH_ONCE", "1"),
                ("VICTORY_COMING_AT_SUBMIT", "1"),
                ("VICTORY_EXACT_FENCE_WAIT", "1"),
                ("VICTORY_TARGETS_FAST", "1"),
                ("VICTORY_THIN_LOCK_BATCH", "1"),
                ("VICTORY_TABLE_FAST_HASH", "1"),
                ("VICTORY_TABLE_CONTENT_DEDUP", "1"),
                ("VICTORY_UAV_FOLD", "1"),
                ("VICTORY_EMU_KEEP_BATCH", "1"),
                ("VICTORY_MESH_MULTI_EI", "1"),
                ("VICTORY_MESH_PACKED_IDX", "0"),
                ("VICTORY_MESH_PACKED", "0"),
                ("VICTORY_INDCLAMP_TARGETED", "1"),
                ("VICTORY_BUF_BARRIER_TARGETED", "1"),
                ("VICTORY_CLAMP_FITS", "1"),
                ("VICTORY_HANG_GUARD", "0"),
                ("VICTORY_RESIDENCY", "1"),
                ("VICTORY_RESIDENCY_PRIORITY", "1"),
                ("VICTORY_INDIRECT_SINGLE_FAST", "1"),
                ("VICTORY_DSTORAGE_INFLATE_CACHE_MB", "32"),
                ("VICTORY_DSTORAGE_LIBDEFLATE", "1"),
                ("VICTORY_AUDIO_MMCSS", "1"),
                ("VICTORY_ROOT_SIGNATURE_CACHE", "1"),
                ("VICTORY_OPT_VIEW_MIRROR", "1"),
                ("VICTORY_OPT_LIST_REUSE", "1"),
                ("VICTORY_OPT_RELEASE_HELD", "1"),
                ("VICTORY_PRELUDE_BATCH", "1"),
                ("VICTORY_LISTS_PER_ALLOCATOR", "16"),
                ("VICTORY_SEGMENT_TIGHT", "85"),
                ("VICTORY_CARD_COMPARE_EVERY", "30"),
                ("VICTORY_CARD_COMPARE_HOT_SPAN", "90"),
                ("VICTORY_CARD_COMPARE_EVERY_AHEAD", "1"),
                ("VICTORY_KEEP_GPU_WRITTEN", "1"),
                ("VICTORY_PLACED_COPIED", "1"),
                ("VICTORY_WINDOW_CAP_MB", "384"),
                ("VICTORY_WINDOW_IDLE_MS", "3000"),
                ("VICTORY_WINDOW_REUSE", "1"),
                ("VICTORY_STAGING_LIMITS", "1"),
                ("VICTORY_TEXTURE_COMPACT", "1"),
                ("VICTORY_TEX_PACE", "0"),
                ("VICTORY_L0_MAX_MB", "512"),
                ("VICTORY_CARD_BUFFERS_MIN_MB", "1"),
                ("VICTORY_CARD_BUFFERS_MIN_KB", "64"),
                ("VICTORY_CARD_BUFFERS_MB", "1024"),
                ("VICTORY_CARD_REHASH_RUNS", "1"),
                ("VICTORY_CARD_COPY_TRIM", "1"),
                ("VICTORY_RELAY_COPY", "1"),
                ("VICTORY_CARD_WINDOWS_MB", "768"),
                ("VICTORY_STREAM_BUDGET_MB", "3072"),
                ("VICTORY_HDR_CLAMP", "1"),
                ("VICTORY_CARD_ROOM_FOR_TARGETS_MB", "1536"),
                ("VICTORY_TEXTURE_ROOM_PERCENT", "90"),
                ("VICTORY_POOL_BLOCK_MB", "16"),
                ("VICTORY_EARLY_TEXTURES_MS", "24"),
                ("VICTORY_BAKE_TEXTURES_MS", "8000"),
                ("VICTORY_LASTING_COMPUTE_WAIT_MS", "50"),
                ("VICTORY_JOIN_COPIES", "1"),
                ("VICTORY_TABLE_SLOT_WORDS", "1"),
                ("VICTORY_RT_MISS", "1"),
                ("VICTORY_NAN_SCRUB", "1"),
                ("VICTORY_SKIP_RT_WORK", "1"),
                ("VICTORY_SKIP_RT_PROBES", "1"),
                ("VICTORY_MESH_SLOT_MB", "32"),
                // Patch v14A: keep Boot #26/#27 warm shader keys (0 recompile), add RECOMP_SKIP_SAME=1
                // (verified safe via heap.seen bitmap in recomp/tables.rs), set THIN_THREADS=2 for 4C/8T
                // A/B testing (THIN default stays 0 until B_Thin2 validates no heap-buffer regression).
                ("VICTORY_THIN", "0"),
                ("VICTORY_THIN_THREADS", "2"),
                ("VICTORY_PORT_DESCRIPTORS", "1"),
                ("VICTORY_RECOMP_SKIP_SAME", "1"),
                ("VICTORY_XMA_REFILL", "1"),
                ("VICTORY_KEEP_REF_LOCAL", "1"),
                ("VICTORY_HELPER_PRIORITY", "1"),
                ("VICTORY_TITLE_PRIORITY_MAX", "0"),
                ("VICTORY_FILL_AHEAD", "1"),
                ("VICTORY_BURY_ASYNC", "1"),
                ("VICTORY_BATCH_FREE", "1"),
                ("VICTORY_LAND_COALESCE", "1"),
                ("VICTORY_LAND_SKIP", "1"),
                ("VICTORY_MAP_THREADS", "1"),
                ("VICTORY_LAND_THREADS", "2"),
                ("VICTORY_EMU_INDEXED", "1"),
                ("VICTORY_EMU_VS_CULL", "1"),
                ("VICTORY_EARLY_DEPTH", "1"),
                ("VICTORY_LUT_SAMPLER_FIX", "1"),
                ("VICTORY_SKIP_CLEAR", "0"),
                ("VICTORY_SKIP_MOVIES", "1"),
                ("VICTORY_CARD_STEPS", "2"),
                ("VICTORY_INDIRECT_WINDOW", "1"),
                ("VICTORY_INDIRECT_BATCH", "2"),
                ("VICTORY_PLACED_ORDER", "1"),
                ("VICTORY_JOIN_PARTS", "16"),
                ("VICTORY_CARD_AWAKE", "0"),
                ("VICTORY_ANISO", "4"),
                ("VICTORY_SHARPEN", "0.45"),
            ];
            for (k, v) in defaults {
                if std::env::var_os(k).is_none() {
                    #[allow(unused_unsafe)]
                    unsafe {
                        std::env::set_var(k, v);
                    }
                }
            }
            if std::env::var_os("VICTORY_BCPACK_CACHE_DIR").is_none() {
                let ssd_dir = if std::path::Path::new(r"C:\GTA6_SSD_Cache\stream_cache").is_dir() {
                    Some(PathBuf::from(r"C:\GTA6_SSD_Cache\stream_cache"))
                } else {
                    std::env::var_os("LOCALAPPDATA")
                        .map(|base| PathBuf::from(base).join("victory-rx580").join("stream_cache"))
                };
                if let Some(dir) = ssd_dir {
                    #[allow(unused_unsafe)]
                    unsafe {
                        std::env::set_var("VICTORY_BCPACK_CACHE_DIR", dir);
                    }
                }
            }
        }
    }
}

fn main() -> Result<()> {
    victory_core::logging::init("info");
    // The audio recorder `run` starts for `VICTORY_AUDIO_CAPTURE`.
    #[cfg(all(windows, feature = "diagnostics"))]
    if victory_hle::modules::audio::capture::child() {
        return Ok(());
    }
    let cli = Cli::parse();
    match cli.command {
        Command::Inspect {
            file,
            imports,
            exports,
        } => inspect::run(&file, imports, exports),
        Command::Census {
            paths,
            strict,
            missing,
        } => census::run(paths, strict, missing),
        Command::LibExports { lib, list } => inspect::lib_exports(&lib, list),
        Command::ShaderInfo {
            paths,
            verbose,
            disasm,
        } => shader::run(paths, verbose || disasm, disasm),
        Command::Translate {
            paths,
            validate,
            pipelines,
            list,
            jobs,
            warm,
        } => {
            // `VICTORY_VIEW_LIMIT=<null slot>`: translate as on a host whose view heap is capped
            if let Some(n) = std::env::var("VICTORY_VIEW_LIMIT").ok().and_then(|v| v.parse().ok()) {
                victory_shader::emit::set_view_heap_limit(n);
            }
            let wave = translate::host_wave::select(
                std::env::var("VICTORY_HOST_WAVE").ok().as_deref(),
                std::env::var("VICTORY_HOST_MAX_WAVE").ok().as_deref(),
                |message| eprintln!("{message}"),
            );
            if let Some(file) = warm {
                return translate::warm(paths, &file, jobs, wave);
            }
            translate::run(paths, validate, pipelines, list, jobs, wave)
        }
        Command::Shaders { paths, jobs, list } => translate::precompile(paths, jobs, list),
        #[cfg(windows)]
        Command::Warm { jobs, limit, again, used, these } => warm::run(jobs, limit, again, used, these),
        Command::Run {
            exe,
            unimplemented,
            strict,
            execute,
            console,
            preset,
            title_args,
        } => {
            let effective_console = if let Some(p) = preset {
                apply_preset(p);
                Console::SeriesS
            } else {
                console
            };
            victory_hle::runtime::set_title_args(title_args);
            run::run(&exe, unimplemented, strict, execute, effective_console)
        }
        #[cfg(all(windows, feature = "diagnostics"))]
        Command::Replay(options) => replay::run(options),
        Command::Config => show_config(),
    }
}

fn show_config() -> Result<()> {
    let cfg = victory_core::Config::load()?;
    let status = |p: &Option<PathBuf>| match p {
        Some(p) if p.exists() => format!("{}", p.display()),
        Some(p) => format!("{}  (does not exist)", p.display()),
        None => "(not set)".to_owned(),
    };
    println!(
        "config file : {}",
        cfg.source
            .as_ref()
            .map_or("(none)".into(), |p| p.display().to_string())
    );
    println!("game_dir    : {}", status(&cfg.game_dir));
    println!("cache_dir   : {}", cfg.cache_dir.display());
    println!("data_dir    : {}", cfg.data_dir.display());
    for t in &cfg.test_titles {
        println!("test_title  : {}", status(&Some(t.clone())));
    }
    for p in cfg
        .game_dir
        .iter()
        .chain(&cfg.test_titles)
        .chain([&cfg.cache_dir, &cfg.data_dir])
    {
        if let Err(e) = victory_core::ensure_outside_repo(p) {
            println!("POLICY VIOLATION: {e}");
        }
    }
    Ok(())
}

/// Paths given on the command line, or the configured game + test titles.
pub(crate) fn default_paths(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    if !paths.is_empty() {
        return Ok(paths);
    }
    let cfg = victory_core::Config::load()?;
    let all: Vec<PathBuf> = cfg.game_dir.into_iter().chain(cfg.test_titles).collect();
    anyhow::ensure!(
        !all.is_empty(),
        "no paths given and none configured (see victory.example.toml)"
    );
    Ok(all)
}
