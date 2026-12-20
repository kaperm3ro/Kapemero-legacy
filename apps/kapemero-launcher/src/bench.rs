//! Starting the game (normal or benchmark) and summarising a benchmark log.

use std::fs;
use std::io::{BufRead, BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::config::LauncherConfig;
use crate::env::{build_env_map, build_live_skip_contents};

const MAX_PREVIEW_LINES: usize = 400;
const MAX_PREVIEW_BYTES: usize = 64 * 1024;
static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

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
    /// Benchmark only: where the report will be written when the game exits.
    pub bench: Option<BenchPaths>,
}

#[derive(Clone)]
pub struct BenchPaths {
    pub stderr: PathBuf,
    pub report: PathBuf,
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
        let dir = PathBuf::from(sanitize_path(&cfg.log_dir));
        fs::create_dir_all(&dir).map_err(|e| format!("Pasta de logs: {e}"))?;
        let ts_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let pid = std::process::id();
        let paths = BenchPaths {
            stderr: dir.join(format!("launcher_bench_{ts_ms}_{pid}_stderr.txt")),
            report: dir.join(format!("launcher_bench_{ts_ms}_{pid}_report.txt")),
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

/// `... 4.00 fps, 250.0 ms/frame (...), 8120 draws/frame` -> (fps, ms, draws)
pub fn parse_3d_fps_sample(line: &str) -> Option<(f64, f64, u64)> {
    let fps_pos = line.find(" fps, ")?;
    let fps = line[..fps_pos].rsplit_once(' ')?.1.parse::<f64>().ok()?;
    let ms = line[fps_pos + 6..].split_once(" ms/frame")?.0.trim().parse::<f64>().ok()?;
    let draws_pos = line.find(" draws/frame")?;
    let draws = line[..draws_pos].rsplit_once(' ')?.1.trim().parse::<u64>().ok()?;
    Some((fps, ms, draws))
}

#[derive(Default, Clone, Debug)]
pub struct Summary {
    pub samples: usize,
    pub mean_fps: f64,
    pub median_fps: f64,
    pub min_fps: f64,
    pub max_fps: f64,
    pub mean_ms: f64,
    pub vs_mesh: usize,
    pub fg_line: Option<String>,
    pub errors: usize,
}

pub fn summarize(stderr_text: &str) -> Summary {
    summarize_reader(Cursor::new(stderr_text.as_bytes()))
}

/// Streams a log or report line-by-line so multi-hundred-MB stderr logs never spike RAM.
pub fn summarize_reader<R: BufRead>(mut reader: R) -> Summary {
    let mut s = Summary::default();
    let (mut fps, mut ms) = (Vec::new(), Vec::new());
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
        // Handle pre-formatted report summary headers accurately (avoid counting "vs_mesh=true : 0 pipelines" as 1).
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
        if line.contains("same-card FG:") && line.contains("in-between frames") {
            s.fg_line = Some(line.split("INFO").last().unwrap_or(&line).trim().to_owned());
        }
        if line.contains("ERROR") || line.contains("panicked") || line.contains("0x887A") {
            s.errors += 1;
        }
        if let Some((f, m, d)) = parse_3d_fps_sample(&line)
            && d >= 500
        {
            fps.push(f);
            ms.push(m);
        }
    }
    if let Some(n) = header_vs_mesh {
        s.vs_mesh = n;
    }
    if let Some(n) = header_errors {
        s.errors = n;
    }
    if !fps.is_empty() {
        fps.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        s.samples = fps.len();
        s.mean_fps = fps.iter().sum::<f64>() / fps.len() as f64;
        s.median_fps = fps[fps.len() / 2];
        s.min_fps = fps[0];
        s.max_fps = fps[fps.len() - 1];
        s.mean_ms = ms.iter().sum::<f64>() / ms.len() as f64;
    }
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
        t.push_str(&format!(
            "Mundo 3D (n={}): média {:.2} FPS ({:.1} ms) | mediana {:.2} | mín {:.2} / máx {:.2}\n",
            s.samples, s.mean_fps, s.mean_ms, s.median_fps, s.min_fps, s.max_fps
        ));
    } else {
        t.push_str("Mundo 3D: nenhuma amostra com 500+ draws/frame.\n");
    }
    if let Some(fg) = &s.fg_line {
        t.push_str(&format!("FrameGen: {fg}\n"));
    }
    t
}

pub fn write_report(paths: &BenchPaths, duration_s: f64, exit: i32) -> String {
    let summary = summarize_file(&paths.stderr);
    let mut text = report_text(&summary, duration_s, exit);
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
    fn parses_fps_lines_and_ansi() {
        let line = "2026-12-17T06:22:10Z INFO victory_gpu::host: 4.25 fps, 235.3 ms/frame (61.2 preparing: ...), 8412 draws/frame, dropped 0";
        let (fps, ms, draws) = parse_3d_fps_sample(line).expect("parsed");
        assert!((fps - 4.25).abs() < 1e-9 && (ms - 235.3).abs() < 1e-9 && draws == 8412);
        assert_eq!(strip_ansi("\u{1b}[2mhello\u{1b}[0m world"), "hello world");
        assert!(parse_3d_fps_sample("nothing here").is_none());
    }

    #[test]
    fn summary_counts_only_world_samples() {
        let log = "x 30.0 fps, 33.3 ms/frame (a), 11 draws/frame\n\
                   x 4.0 fps, 250.0 ms/frame (a), 8000 draws/frame\n\
                   x 6.0 fps, 150.0 ms/frame (a), 9000 draws/frame\n\
                   vs_mesh=true\n";
        let s = summarize(log);
        assert_eq!((s.samples, s.vs_mesh), (2, 1));
        assert!((s.mean_fps - 5.0).abs() < 1e-9 && (s.mean_ms - 200.0).abs() < 1e-9);
        assert!(report_text(&s, 10.0, 0).contains("n=2"));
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
    fn atomic_write_and_capped_preview_work() {
        let dir = std::env::temp_dir().join(format!("kapemero_bench_test_{}", std::process::id()));
        let file = dir.join("sample.txt");
        let big = (0..500).map(|i| format!("line {i:04}: some benchmark text\n")).collect::<String>();
        atomic_write(&file, &big).expect("atomic write");
        let preview = read_preview_capped(&file).expect("capped preview");
        assert!(preview.contains("truncado na prévia"));
        assert!(preview.lines().count() <= MAX_PREVIEW_LINES + 4);
        let _ = fs::remove_dir_all(&dir);
    }
}
