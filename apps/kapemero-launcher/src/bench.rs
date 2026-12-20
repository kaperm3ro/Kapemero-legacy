//! Starting the game (normal or benchmark) and summarising a benchmark log
//! with steady-state separation (`being made == 0`), frametime percentiles (p95/p99),
//! CPU/GPU/VRAM/DDR3 memory census, FrameGen stats, and append-only CSV logging.

use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::config::LauncherConfig;
use crate::env::{build_env_map, build_live_skip_contents};

const MAX_PREVIEW_LINES: usize = 400;
const MAX_PREVIEW_BYTES: usize = 64 * 1024;
static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

const CSV_HEADER: &str = "timestamp_ms,duration_s,exit_code,profile,fg_mode,warm_samples,cold_skipped,mean_fps,median_fps,min_fps,max_fps,mean_ms,p95_ms,p99_ms,prep_ms,gpu_ms,mean_draws,peak_commit_mb,peak_shared_mb,vs_mesh,fg_gpu_ms,fg_fallback_pct,dstorage_hit_pct,errors";

/// Strips surrounding whitespace and Explorer "Copy as path" quotes (`"..."`).
pub fn sanitize_path(raw: &str) -> &str {
    let mut s = raw.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s = &s[1..s.len() - 1];
    }
    s.trim()
}

/// Atomically writes `content` to `dest` via a sibling temporary file + rename so
/// live readers (`victory.exe` polling `kapemero_live_skip.txt`) never see a truncated file.
pub fn atomic_write(dest: &Path, content: &str) -> Result<(), String> {
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("Falha ao criar pasta {}: {e}", parent.display()))?;
    let name = dest.file_name().and_then(|n| n.to_str()).unwrap_or("kapemero.tmp");
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{name}.{}.{seq}.tmp", std::process::id()));
    fs::write(&tmp, content).map_err(|e| format!("Falha ao gravar temporário {}: {e}", tmp.display()))?;

    let mut last_err = None;
    for attempt in 0..4 {
        match fs::rename(&tmp, dest) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 3 {
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
            }
        }
    }
    let _ = fs::remove_file(&tmp);
    Err(format!(
        "Falha ao atualizar {}: {}",
        dest.display(),
        last_err.map_or_else(|| "erro desconhecido".into(), |e| e.to_string())
    ))
}

pub struct Launch {
    pub child: Child,
    /// Benchmark only: where the report and CSV will be written when the game exits.
    pub bench: Option<BenchPaths>,
}

#[derive(Clone)]
pub struct BenchPaths {
    pub stderr: PathBuf,
    pub report: PathBuf,
    pub csv: PathBuf,
    pub ts_ms: u128,
    pub profile: String,
    pub fg_mode: String,
}

pub fn save_config(cfg: &LauncherConfig) -> Result<PathBuf, String> {
    let cfg_path = LauncherConfig::config_path();
    atomic_write(&cfg_path, &cfg.to_kv_text())?;
    write_live_skip(cfg)
}

/// Rewrites only the live control file (what the engine re-reads while the game runs).
pub fn write_live_skip(cfg: &LauncherConfig) -> Result<PathBuf, String> {
    let p = LauncherConfig::live_skip_path();
    atomic_write(&p, &build_live_skip_contents(cfg))?;
    Ok(p)
}

pub fn preflight(cfg: &LauncherConfig) -> Result<(), String> {
    let victory = PathBuf::from(sanitize_path(&cfg.victory_exe));
    if !victory.is_file() {
        return Err(format!("Motor victory.exe não encontrado:\n{}", victory.display()));
    }
    let core = victory.parent().map(|p| p.join("D3D12").join("D3D12Core.dll")).unwrap_or_default();
    if !core.is_file() {
        return Err(format!("D3D12Core.dll ausente ao lado do motor:\n{}\nCopie a pasta D3D12 para junto do victory.exe.", core.display()));
    }
    let game = Path::new(sanitize_path(&cfg.game_exe));
    if !game.is_file() {
        return Err(format!("Executável do GTA VI não encontrado:\n{}", game.display()));
    }
    Ok(())
}

pub fn launch(cfg: &LauncherConfig, benchmark: bool) -> Result<Launch, String> {
    preflight(cfg)?;
    let skip = save_config(cfg)?;
    let victory = PathBuf::from(sanitize_path(&cfg.victory_exe));
    let game_exe = sanitize_path(&cfg.game_exe);
    let work = victory.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let mut cmd = Command::new(&victory);
    cmd.current_dir(&work)
        .args(["run", "--execute", "--console", "series-s", "--preset", "kapemero-legacy"])
        .arg(game_exe);
    for (k, v) in build_env_map(cfg, &skip) {
        cmd.env(k, v);
    }
    let mut bench = None;
    if benchmark {
        cmd.env("VICTORY_RAM_CENSUS", "1");
        cmd.env("VICTORY_MEM_IO_LOG", "1");
        let dir = PathBuf::from(sanitize_path(&cfg.log_dir));
        fs::create_dir_all(&dir).map_err(|e| format!("Pasta de logs: {e}"))?;
        let ts_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let pid = std::process::id();
        let paths = BenchPaths {
            stderr: dir.join(format!("launcher_bench_{ts_ms}_{pid}_stderr.txt")),
            report: dir.join(format!("launcher_bench_{ts_ms}_{pid}_report.txt")),
            csv: dir.join("benchmarks_launcher.csv"),
            ts_ms,
            profile: cfg.profile_label().to_owned(),
            fg_mode: cfg.fg_label().to_owned(),
        };
        let out = fs::File::create(dir.join(format!("launcher_bench_{ts_ms}_{pid}_stdout.txt"))).map_err(|e| e.to_string())?;
        let err = fs::File::create(&paths.stderr).map_err(|e| e.to_string())?;
        cmd.stdout(Stdio::from(out)).stderr(Stdio::from(err));
        bench = Some(paths);
    } else {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
    }
    let child = cmd.spawn().map_err(|e| format!("Falha ao iniciar o motor: {e}"))?;
    Ok(Launch { child, bench })
}

pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(ch) = it.next() {
        if ch == '\u{1b}' && it.peek() == Some(&'[') {
            it.next();
            for c in it.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[derive(Clone, Copy, Debug)]
pub struct FrameSample {
    pub fps: f64,
    pub ms: f64,
    pub prep_ms: Option<f64>,
    pub gpu_ms: Option<f64>,
    pub draws: u64,
    pub being_made: u64,
}

fn parse_number_before(s: &str, marker: &str) -> Option<f64> {
    let pos = s.find(marker)?;
    let prefix = s[..pos].trim_end();
    let tok = prefix
        .rsplit(|c: char| !c.is_ascii_digit() && c != '.')
        .next()?;
    tok.parse::<f64>().ok()
}

fn parse_number_after(s: &str, marker: &str) -> Option<f64> {
    let pos = s.find(marker)? + marker.len();
    let rest = s[pos..].trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(rest.len());
    rest[..end].parse::<f64>().ok()
}

/// Parses a `victory_gpu::host` telemetry line:
/// `... 4.25 fps, 235.3 ms/frame (39.1 preparing: ...; 180.5 on the GPU; ...), 8412 draws/frame, dropped 0 ... (0 being made)`
pub fn parse_3d_sample(line: &str) -> Option<FrameSample> {
    let fps_pos = line.find(" fps, ")?;
    let fps = line[..fps_pos].rsplit_once(' ')?.1.parse::<f64>().ok()?;
    let ms = line[fps_pos + 6..].split_once(" ms/frame")?.0.trim().parse::<f64>().ok()?;
    let draws_pos = line.find(" draws/frame")?;
    let draws = line[..draws_pos].rsplit_once(' ')?.1.trim().parse::<u64>().ok()?;
    let prep_ms = parse_number_before(line, " preparing:");
    let gpu_ms = parse_number_before(line, " on the GPU");
    let being_made = parse_number_before(line, " being made)").map_or(0, |v| v as u64);
    Some(FrameSample { fps, ms, prep_ms, gpu_ms, draws, being_made })
}

fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p.clamp(0.0, 1.0)).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

#[derive(Default, Clone, Debug)]
pub struct Summary {
    pub samples: usize,
    pub cold_skipped: usize,
    pub cold_only: bool,
    pub mean_fps: f64,
    pub median_fps: f64,
    pub min_fps: f64,
    pub max_fps: f64,
    pub mean_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub mean_prep_ms: f64,
    pub mean_gpu_ms: f64,
    pub mean_draws: u64,
    pub peak_commit_mb: f64,
    pub peak_shared_mb: f64,
    pub vs_mesh: usize,
    pub fg_line: Option<String>,
    pub fg_gpu_ms: Option<f64>,
    pub fg_fallback_pct: Option<f64>,
    pub dstorage_hit_pct: Option<f64>,
    pub errors: usize,
}

pub fn summarize(stderr_text: &str) -> Summary {
    summarize_reader(Cursor::new(stderr_text.as_bytes()))
}

/// Streams a log or report line-by-line so multi-hundred-MB stderr logs never spike RAM.
pub fn summarize_reader<R: BufRead>(mut reader: R) -> Summary {
    let mut s = Summary::default();
    let mut warm: Vec<FrameSample> = Vec::new();
    let mut cold: Vec<FrameSample> = Vec::new();
    let mut header_vs_mesh: Option<usize> = None;
    let mut header_errors: Option<usize> = None;
    let mut buf = Vec::with_capacity(512);
    loop {
        buf.clear();
        let Ok(n) = reader.read_until(b'\n', &mut buf) else { break };
        if n == 0 {
            break;
        }
        let raw = String::from_utf8_lossy(&buf);
        let raw = raw.trim_end_matches(['\r', '\n']);
        let line = strip_ansi(raw);

        // Pre-formatted report summary headers take precedence over raw counting.
        if let Some(rest) = line.strip_prefix("vs_mesh=true")
            && let Some((_, num)) = rest.split_once(':')
            && let Some(n) = num.split_whitespace().next().and_then(|t| t.parse::<usize>().ok())
        {
            header_vs_mesh = Some(n);
            continue;
        }
        if let Some(rest) = line.strip_prefix("Fatal/Errors")
            && let Some((_, num)) = rest.split_once(':')
            && let Some(n) = num.split_whitespace().next().and_then(|t| t.parse::<usize>().ok())
        {
            header_errors = Some(n);
            continue;
        }

        if line.contains("vs_mesh=true") {
            s.vs_mesh += 1;
        }
        if line.contains("same-card FG:") {
            if line.contains("in-between frames") {
                s.fg_line = Some(line.split("INFO").last().unwrap_or(&line).trim().to_owned());
                if let Some(v) = parse_number_after(&line, "GPU ") {
                    s.fg_gpu_ms = Some(v);
                }
            }
            if line.contains("% of pixels fell back")
                && let Some(v) = parse_number_before(&line, " % of pixels fell back")
            {
                s.fg_fallback_pct = Some(v);
            }
        }
        if line.contains("mem/io 60s") {
            if let Some(v) = parse_number_after(&line, "commit=") {
                s.peak_commit_mb = s.peak_commit_mb.max(v);
            }
            if let Some(v) = parse_number_after(&line, "shared=") {
                s.peak_shared_mb = s.peak_shared_mb.max(v);
            }
        } else if line.contains("RAM/VRAM census") {
            if let Some(v) = parse_number_after(&line, "proc_priv=") {
                s.peak_commit_mb = s.peak_commit_mb.max(v);
            }
            if let Some(v) = parse_number_after(&line, "sh=") {
                s.peak_shared_mb = s.peak_shared_mb.max(v);
            }
        }
        if line.contains("dstorage: sharded zlib LRU cache stats")
            && let Some(v) = parse_number_after(&line, "hit_pct=")
        {
            s.dstorage_hit_pct = Some(v);
        }
        if line.contains("ERROR") || line.contains("panicked") || line.contains("0x887A") || line.contains("0xC000001D") {
            s.errors += 1;
        }
        if let Some(sample) = parse_3d_sample(&line)
            && sample.draws >= 500
        {
            if sample.being_made == 0 {
                warm.push(sample);
            } else {
                cold.push(sample);
            }
        }
    }

    if let Some(n) = header_vs_mesh {
        s.vs_mesh = n;
    }
    if let Some(n) = header_errors {
        s.errors = n;
    }

    s.cold_skipped = cold.len();
    let chosen = if !warm.is_empty() {
        &warm
    } else if !cold.is_empty() {
        s.cold_only = true;
        &cold
    } else {
        return s;
    };

    let mut fps: Vec<f64> = chosen.iter().map(|x| x.fps).collect();
    let mut ms: Vec<f64> = chosen.iter().map(|x| x.ms).collect();
    fps.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    s.samples = chosen.len();
    s.mean_fps = fps.iter().sum::<f64>() / fps.len() as f64;
    s.median_fps = fps[fps.len() / 2];
    s.min_fps = fps[0];
    s.max_fps = fps[fps.len() - 1];
    s.mean_ms = ms.iter().sum::<f64>() / ms.len() as f64;
    s.p95_ms = percentile_sorted(&ms, 0.95);
    s.p99_ms = percentile_sorted(&ms, 0.99);

    let preps: Vec<f64> = chosen.iter().filter_map(|x| x.prep_ms).collect();
    if !preps.is_empty() {
        s.mean_prep_ms = preps.iter().sum::<f64>() / preps.len() as f64;
    }
    let gpus: Vec<f64> = chosen.iter().filter_map(|x| x.gpu_ms).collect();
    if !gpus.is_empty() {
        s.mean_gpu_ms = gpus.iter().sum::<f64>() / gpus.len() as f64;
    }
    s.mean_draws = (chosen.iter().map(|x| u128::from(x.draws)).sum::<u128>() / chosen.len() as u128) as u64;
    s
}

pub fn summarize_file(path: &Path) -> Summary {
    let Ok(file) = fs::File::open(path) else {
        return Summary::default();
    };
    summarize_reader(BufReader::with_capacity(64 * 1024, file))
}

/// Reads a bounded preview of a text report so DirectWrite never lays out megabytes per frame.
pub fn read_preview_capped(path: &Path) -> std::io::Result<String> {
    let file = fs::File::open(path)?;
    let mut reader = BufReader::with_capacity(16 * 1024, file);
    let mut out = String::new();
    let mut buf = Vec::with_capacity(256);
    let mut lines = 0usize;
    let mut truncated = false;
    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf)?;
        if n == 0 {
            break;
        }
        let line = String::from_utf8_lossy(&buf);
        if lines >= MAX_PREVIEW_LINES || out.len() + line.len() > MAX_PREVIEW_BYTES {
            truncated = true;
            break;
        }
        out.push_str(&line);
        lines += 1;
    }
    if truncated {
        out.push_str("\n[... relatório truncado na prévia; clique em \"Abrir Relatório\" para ver completo ...]\n");
    }
    Ok(out)
}

pub fn report_text(s: &Summary, duration_s: f64, exit: i32) -> String {
    let mut t = format!("=== KAPEMERO LAUNCHER BENCHMARK ===\nDuração: {duration_s:.1} s | ExitCode: {exit}\n");
    t.push_str(&format!("Pipelines Mesh-VS: {} | Erros no log: {}\n", s.vs_mesh, s.errors));
    if s.samples > 0 {
        let mode = if s.cold_only { "compilação fria" } else { "warm steady-state" };
        t.push_str(&format!(
            "Mundo 3D ({mode}, n={}, frias ignoradas={}): média {:.2} FPS ({:.1} ms) | mediana {:.2} | mín {:.2} / máx {:.2}\n",
            s.samples, s.cold_skipped, s.mean_fps, s.mean_ms, s.median_fps, s.min_fps, s.max_fps
        ));
        t.push_str(&format!(
            "Frametime p95: {:.1} ms | p99: {:.1} ms | CPU prep: {:.1} ms | GPU: {:.1} ms | Draws médios: {}\n",
            s.p95_ms, s.p99_ms, s.mean_prep_ms, s.mean_gpu_ms, s.mean_draws
        ));
    } else {
        t.push_str("Mundo 3D: nenhuma amostra com 500+ draws/frame.\n");
    }
    if s.peak_commit_mb > 0.0 || s.peak_shared_mb > 0.0 {
        t.push_str(&format!(
            "Memória pico: Commit {:.0} MB | DDR3 Shared Spill {:.0} MB\n",
            s.peak_commit_mb, s.peak_shared_mb
        ));
    }
    if let Some(hit) = s.dstorage_hit_pct {
        t.push_str(&format!("DirectStorage LRU Hit Rate: {hit:.1}%\n"));
    }
    if let Some(fg) = &s.fg_line {
        t.push_str(&format!("FrameGen: {fg}\n"));
    }
    if let Some(fb) = s.fg_fallback_pct {
        t.push_str(&format!("FrameGen Fallback: {fb:.1}%\n"));
    }
    t
}

pub fn append_csv_row(paths: &BenchPaths, s: &Summary, duration_s: f64, exit: i32) {
    if let Some(parent) = paths.csv.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let need_header = !paths.csv.is_file() || fs::metadata(&paths.csv).map_or(true, |m| m.len() == 0);
    let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&paths.csv) else {
        return;
    };
    if need_header {
        let _ = writeln!(f, "{CSV_HEADER}");
    }
    let opt = |v: Option<f64>| v.map_or_else(String::new, |x| format!("{x:.2}"));
    let safe_prof = paths.profile.replace(',', ";");
    let safe_fg = paths.fg_mode.replace(',', ";");
    let _ = writeln!(
        f,
        "{},{:.1},{},{},{},{},{},{:.2},{:.2},{:.2},{:.2},{:.1},{:.1},{:.1},{:.1},{:.1},{},{:.0},{:.0},{},{},{},{},{}",
        paths.ts_ms,
        duration_s,
        exit,
        safe_prof,
        safe_fg,
        if s.cold_only { 0 } else { s.samples },
        s.cold_skipped,
        s.mean_fps,
        s.median_fps,
        s.min_fps,
        s.max_fps,
        s.mean_ms,
        s.p95_ms,
        s.p99_ms,
        s.mean_prep_ms,
        s.mean_gpu_ms,
        s.mean_draws,
        s.peak_commit_mb,
        s.peak_shared_mb,
        s.vs_mesh,
        opt(s.fg_gpu_ms),
        opt(s.fg_fallback_pct),
        opt(s.dstorage_hit_pct),
        s.errors,
    );
}

pub fn write_report(paths: &BenchPaths, duration_s: f64, exit: i32) -> String {
    let summary = summarize_file(&paths.stderr);
    append_csv_row(paths, &summary, duration_s, exit);
    let mut text = report_text(&summary, duration_s, exit);
    text.push_str(&format!("CSV: {}\n", paths.csv.display()));
    text.push_str(&format!("Log: {}\n", paths.stderr.display()));
    let _ = atomic_write(&paths.report, &text);
    text
}

/// Newest `*_report.txt` in `dir`.
pub fn latest_report(dir: &Path) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with("_report.txt"))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fps_prep_gpu_and_ansi() {
        let line = "2026-12-20T08:13:20Z INFO victory_gpu::host: 4.25 fps, 235.3 ms/frame (39.1 preparing: copies 12.5 ms 0.0 MB, textures 2.1 ms 0.0 MB; 182.4 on the GPU; 4.2 copying back 0.0 MB), 8412 draws/frame, dropped 0 without a host pipeline (0 being made)";
        let sample = parse_3d_sample(line).expect("parsed");
        assert!((sample.fps - 4.25).abs() < 1e-9);
        assert!((sample.ms - 235.3).abs() < 1e-9);
        assert!((sample.prep_ms.unwrap() - 39.1).abs() < 1e-9);
        assert!((sample.gpu_ms.unwrap() - 182.4).abs() < 1e-9);
        assert_eq!(sample.draws, 8412);
        assert_eq!(sample.being_made, 0);
        assert_eq!(strip_ansi("\u{1b}[2mhello\u{1b}[0m world"), "hello world");
        assert!(parse_3d_sample("nothing here").is_none());
    }

    #[test]
    fn summary_filters_cold_and_parses_memory_fg_and_lru() {
        let log = "\
x 30.0 fps, 33.3 ms/frame (0.2 preparing: copies 0.1 ms; 0.0 on the GPU; 0.0 copying back), 11 draws/frame, dropped 0 (0 being made)\n\
x 1.5 fps, 666.7 ms/frame (90.0 preparing: copies 10.0 ms; 200.0 on the GPU; 1.0 copying back), 7000 draws/frame, dropped 0 (12 being made)\n\
x 4.0 fps, 250.0 ms/frame (40.0 preparing: copies 10.0 ms; 190.0 on the GPU; 1.0 copying back), 8000 draws/frame, dropped 0 (0 being made)\n\
x 5.0 fps, 200.0 ms/frame (30.0 preparing: copies 8.0 ms; 150.0 on the GPU; 1.0 copying back), 9000 draws/frame, dropped 0 (0 being made)\n\
INFO mem/io 60s (VICTORY_MEM_IO_LOG=1): commit=13420MB ws=7210MB(peak=7400MB) | vram=5100/6656MB shared=4144MB | delta60s: io_read=10.0MB\n\
INFO victory_gpu::igpu_fg: same-card FG: 9.2 in-between frames a second, GPU 2.0 ms per in-between frame (flow 1.6, interpolate 0.4, present 0.0)\n\
INFO victory_gpu::igpu_fg: same-card FG: 0.7 % of pixels fell back, 0 frames repeated\n\
INFO dstorage: sharded zlib LRU cache stats hits=512 misses=128 hit_pct=80.0% live_mib=24.2 evictions=0\n\
vs_mesh=true\n";
        let s = summarize(log);
        assert_eq!((s.samples, s.cold_skipped, s.cold_only, s.vs_mesh), (2, 1, false, 1));
        assert!((s.mean_fps - 4.5).abs() < 1e-9);
        assert!((s.mean_ms - 225.0).abs() < 1e-9);
        assert!((s.p95_ms - 250.0).abs() < 1e-9);
        assert!((s.mean_prep_ms - 35.0).abs() < 1e-9);
        assert!((s.mean_gpu_ms - 170.0).abs() < 1e-9);
        assert_eq!(s.mean_draws, 8500);
        assert!((s.peak_commit_mb - 13420.0).abs() < 1e-6);
        assert!((s.peak_shared_mb - 4144.0).abs() < 1e-6);
        assert!((s.fg_gpu_ms.unwrap() - 2.0).abs() < 1e-6);
        assert!((s.fg_fallback_pct.unwrap() - 0.7).abs() < 1e-6);
        assert!((s.dstorage_hit_pct.unwrap() - 80.0).abs() < 1e-6);
        let txt = report_text(&s, 120.0, 0);
        assert!(txt.contains("p95: 250.0 ms") && txt.contains("4144 MB") && txt.contains("80.0%"));
    }

    #[test]
    fn summary_parses_existing_report_headers() {
        let rep = "vs_mesh=true   : 0 pipelines\nFatal/Errors   : 0\n";
        let s = summarize(rep);
        assert_eq!(s.vs_mesh, 0);
        assert_eq!(s.errors, 0);
        let rep2 = "vs_mesh=true   : 1211 pipelines\nFatal/Errors   : 2\n";
        let s2 = summarize(rep2);
        assert_eq!(s2.vs_mesh, 1211);
        assert_eq!(s2.errors, 2);
    }

    #[test]
    fn sanitize_path_strips_quotes_and_spaces() {
        assert_eq!(sanitize_path(r#"  "E:\Grand Theft Auto VI\game.exe"  "#), r"E:\Grand Theft Auto VI\game.exe");
        assert_eq!(sanitize_path(r"C:\GTA6_Work\victory.exe"), r"C:\GTA6_Work\victory.exe");
    }

    #[test]
    fn atomic_write_capped_preview_and_csv_work() {
        let dir = std::env::temp_dir().join(format!("kapemero_bench_test_{}", std::process::id()));
        let file = dir.join("sample.txt");
        let big = (0..500).map(|i| format!("line {i:04}: some benchmark text\n")).collect::<String>();
        atomic_write(&file, &big).expect("atomic write");
        let preview = read_preview_capped(&file).expect("capped preview");
        assert!(preview.contains("truncado na prévia"));
        assert!(preview.lines().count() <= MAX_PREVIEW_LINES + 4);

        let paths = BenchPaths {
            stderr: file.clone(),
            report: dir.join("out_report.txt"),
            csv: dir.join("benchmarks_launcher.csv"),
            ts_ms: 1700000000000,
            profile: "Equilibrado RX 580".into(),
            fg_mode: "2x".into(),
        };
        let mut s = Summary::default();
        s.samples = 10;
        s.mean_fps = 4.25;
        s.p95_ms = 260.0;
        append_csv_row(&paths, &s, 180.0, 0);
        let csv_txt = fs::read_to_string(&paths.csv).expect("csv created");
        assert!(csv_txt.starts_with(CSV_HEADER));
        assert!(csv_txt.contains("Equilibrado RX 580,2x,10,0,4.25"));
        let _ = fs::remove_dir_all(&dir);
    }
}
