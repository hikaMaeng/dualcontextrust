use super::{
    code_index::{self, Limits as FileLimits},
    top_k, unavailable, web,
};
use crate::domain::{
    workspace::{evidence::file_citation, Material, Researcher, ResearcherKind},
    AppError,
};
use reqwest::Url;
use std::{
    env, fs,
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::OnceLock,
    time::{Duration, Instant},
};

pub(super) async fn search(
    project: &str,
    researcher: &Researcher,
    query: &str,
) -> Result<Vec<Material>, AppError> {
    read(
        project,
        researcher,
        Some(query),
        top_k(&researcher.config, 5),
    )
    .await
}

pub(super) async fn sample(
    project: &str,
    researcher: &Researcher,
    limit: usize,
) -> Result<Vec<Material>, AppError> {
    read(project, researcher, None, limit).await
}

async fn read(
    project: &str,
    researcher: &Researcher,
    query: Option<&str>,
    top: usize,
) -> Result<Vec<Material>, AppError> {
    let mut relative = PathBuf::from(researcher.config["path"].as_str().unwrap_or(""));
    let git = researcher.kind == ResearcherKind::Codebase && researcher.config["source"] == "git";
    let root = if git {
        relative = PathBuf::from(researcher.config["subPath"].as_str().unwrap_or(""));
        repository(project, researcher).await?
    } else {
        let base = env::var_os("DC_SOURCE_ROOT")
            .map(PathBuf::from)
            .ok_or_else(|| unavailable("Source directory is not mounted"))?;
        if env::var("DC_SOURCE_PROJECT").as_deref() != Ok(project) {
            return Err(unavailable(
                "Source directory is not available to this project",
            ));
        }
        if let Ok(path) = relative.strip_prefix("workspace") {
            relative = path.into();
        }
        if relative.as_os_str().is_empty() {
            return Err(unavailable("Source folder must be configured"));
        }
        base
    };
    if relative
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(unavailable(
            "Source path must be relative to the source root",
        ));
    }
    let root = root
        .canonicalize()
        .map_err(|_| unavailable("Source root is unavailable"))?;
    let target = root
        .join(relative)
        .canonicalize()
        .map_err(|_| unavailable("Source folder is unavailable"))?;
    if !target.starts_with(&root) || !target.is_dir() {
        return Err(unavailable("Source folder is outside the configured root"));
    }
    let sampling = query.is_none();
    let query = query.unwrap_or_default().to_lowercase();
    let terms: Vec<_> = query
        .split(|ch: char| !ch.is_alphanumeric() && ch != '_')
        .filter(|word| {
            word.chars().count() >= 2
                && ![
                    "what",
                    "how",
                    "does",
                    "with",
                    "where",
                    "the",
                    "and",
                    "that",
                    "에서",
                    "어떻게",
                ]
                .contains(word)
        })
        .map(str::to_owned)
        .take(48)
        .collect();
    if terms.is_empty() && !sampling {
        return Ok(vec![]);
    }
    let max_files = researcher.config["maxFiles"]
        .as_u64()
        .unwrap_or(2000)
        .clamp(10, 5000);
    let max_bytes = researcher.config["maxRepoMB"]
        .as_u64()
        .unwrap_or(100)
        .clamp(1, 500)
        * 1024
        * 1024;
    let max_seconds = researcher.config["maxIndexSeconds"]
        .as_u64()
        .unwrap_or(120)
        .clamp(10, 600);
    let codebase = researcher.kind == ResearcherKind::Codebase;
    let grouped = codebase && researcher.config["projects"] == true;
    let refresh = Duration::from_secs(
        researcher.config["refreshHours"]
            .as_u64()
            .unwrap_or(24)
            .min(720)
            * 3600,
    );
    tokio::task::spawn_blocking(move || {
        let limits = FileLimits {
            files: max_files,
            bytes: max_bytes,
            time: Duration::from_secs(max_seconds),
        };
        if grouped {
            return search_projects(&target, &query, top, limits, refresh, sampling);
        }
        if codebase {
            return code_index::read(&target, &query, top, limits, refresh, sampling);
        }
        index(&target, &terms, top, limits, sampling)
    })
    .await
    .map_err(|_| unavailable("File search failed"))
}

fn search_projects(
    root: &Path,
    query: &str,
    top: usize,
    limits: FileLimits,
    refresh: Duration,
    sampling: bool,
) -> Vec<Material> {
    let Ok(dirs) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut all = dirs
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_type()
                .is_ok_and(|kind| kind.is_dir() && !kind.is_symlink())
        })
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if name.starts_with('.')
                || ["node_modules", "dist", "build", "private"].contains(&name.as_str())
            {
                return None;
            }
            Some((name, entry.path()))
        })
        .collect::<Vec<_>>();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    let words = query
        .split(|ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch, '_' | '.' | '-'))
        .collect::<Vec<_>>();
    let named = all
        .iter()
        .filter(|(name, _)| {
            name.len() >= 3 && words.iter().any(|word| name.eq_ignore_ascii_case(word))
        })
        .cloned()
        .collect::<Vec<_>>();
    let chosen = if named.is_empty() { all } else { named };
    let start = Instant::now();
    let mut scored = Vec::new();
    for (name, path) in chosen.into_iter().take(128) {
        let rem = limits.time.saturating_sub(start.elapsed());
        if rem.is_zero() {
            break;
        }
        for mut entry in code_index::read(
            &path,
            query,
            top,
            FileLimits {
                time: rem,
                ..limits
            },
            refresh,
            sampling,
        ) {
            entry.title = format!("[{name}] {}", entry.title);
            entry.origin = entry.origin.map(|origin| format!("{name}/{origin}"));
            scored.push(entry);
        }
        if sampling && scored.len() >= top {
            break;
        }
    }
    scored.sort_by(|a, b| {
        b.score
            .unwrap_or_default()
            .total_cmp(&a.score.unwrap_or_default())
            .then_with(|| a.title.cmp(&b.title))
    });
    scored.truncate(top);
    scored
}

fn index(
    root: &Path,
    terms: &[String],
    top: usize,
    limits: FileLimits,
    sampling: bool,
) -> Vec<Material> {
    let started = Instant::now();
    let mut directories = vec![root.to_owned()];
    let mut examined = 0;
    let mut bytes = 0;
    let mut found = Vec::new();
    let mut entries_seen = 0usize;
    'scan: while let Some(directory) = directories.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            entries_seen += 1;
            if examined >= limits.files
                || bytes >= limits.bytes
                || entries_seen > 60_000
                || started.elapsed() > limits.time
            {
                break 'scan;
            }
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let lower = name.to_ascii_lowercase();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.')
                || kind.is_symlink()
                || [
                    "target",
                    "node_modules",
                    "dist",
                    "vendor",
                    "build",
                    "__pycache__",
                    "test",
                    "tests",
                    "secrets",
                    "private",
                ]
                .contains(&lower.as_str())
            {
                continue;
            }
            if kind.is_dir() {
                directories.push(path);
                continue;
            }
            if !kind.is_file()
                || lower.contains("credentials")
                || lower.contains("secret")
                || lower.contains("password")
                || lower.ends_with(".lock")
            {
                continue;
            }
            let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");
            if ![
                "rs", "ts", "tsx", "js", "jsx", "mjs", "py", "go", "java", "kt", "c", "h", "cpp",
                "hpp", "cs", "rb", "php", "swift", "sh", "ps1", "md", "txt", "rst", "toml", "json",
                "yaml", "yml", "html", "css", "sql",
            ]
            .contains(&extension)
                && !["Dockerfile", "Makefile", "README"].contains(&name.as_ref())
            {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.len() > 256 * 1024 {
                continue;
            }
            examined += 1;
            bytes += meta.len();
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            let title = relative.to_string_lossy();
            let path_score = terms
                .iter()
                .filter(|t| title.to_lowercase().contains(t.as_str()))
                .count();
            let lines: Vec<_> = content.split_inclusive('\n').collect();
            let mut best = (0, 0);
            for (i, line) in lines.iter().enumerate() {
                let line = line.to_lowercase();
                let score = terms.iter().filter(|t| line.contains(t.as_str())).count();
                if score > best.0 {
                    best = (score, i);
                }
            }
            let score = best.0 + path_score;
            if score == 0 && !sampling {
                continue;
            }
            let start = best.1.saturating_sub(8);
            let start_byte = lines[..start].iter().map(|line| line.len()).sum::<usize>();
            let window_bytes = lines
                .iter()
                .skip(start)
                .take(24)
                .map(|line| line.len())
                .sum::<usize>();
            let text = &content[start_byte..start_byte + window_bytes];
            let text = &text[..text.floor_char_boundary(8400)];
            if text.trim().is_empty() {
                continue;
            }
            let origin = format!("{}:{}", relative.display(), start + 1);
            let source = path.to_string_lossy();
            found.push(Material {
                title: title.to_string(),
                text: text.into(),
                origin: Some(origin.clone()),
                score: Some(score as f64),
                citation: file_citation(
                    "file",
                    &source,
                    &title,
                    &origin,
                    &content,
                    start_byte,
                    start_byte + text.len(),
                ),
            });
            if sampling && found.len() >= top {
                break 'scan;
            }
        }
    }
    found.sort_by(|a, b| {
        b.score
            .unwrap_or_default()
            .total_cmp(&a.score.unwrap_or_default())
            .then_with(|| a.title.cmp(&b.title))
    });
    found.truncate(top);
    found
}

async fn repository(project: &str, researcher: &Researcher) -> Result<PathBuf, AppError> {
    use sha2::{Digest, Sha256};
    let url = researcher.config["url"]
        .as_str()
        .and_then(|value| Url::parse(value).ok())
        .filter(|url| {
            url.scheme() == "https"
                && web::public_page(url)
                && url.query().is_none()
                && url.fragment().is_none()
                && url.as_str().len() <= 300
                && url.path_segments().is_some_and(|segments| {
                    let parts = segments.filter(|part| !part.is_empty()).collect::<Vec<_>>();
                    parts.len() >= 2
                        && parts.iter().all(|part| {
                            part.bytes().all(|ch| {
                                ch.is_ascii_alphanumeric()
                                    || matches!(ch, b'_' | b'.' | b'~' | b'%' | b'+' | b'-')
                            })
                        })
                })
        })
        .ok_or_else(|| {
            unavailable("Git source must be a public HTTPS repository on a supported host")
        })?;
    let reference = researcher.config["ref"].as_str().unwrap_or("");
    if reference.starts_with('-')
        || reference.contains("..")
        || !reference
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/'))
    {
        return Err(unavailable("Invalid Git ref"));
    }
    let key = format!(
        "{:x}",
        Sha256::digest(format!("{project}\n{url}\n{reference}"))
    );
    let base = env::temp_dir().join("dualcontextrust-code");
    let target = base.join(&key);
    let interval = Duration::from_secs(
        researcher.config["refreshHours"]
            .as_u64()
            .unwrap_or(24)
            .min(720)
            * 3600,
    );
    if let Some(path) = latest_clone(&target, &key, interval) {
        return Ok(path);
    }
    static CLONING: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    let _lock = CLONING
        .get_or_init(tokio::sync::Mutex::default)
        .lock()
        .await;
    if let Some(path) = latest_clone(&target, &key, interval) {
        return Ok(path);
    }
    fs::create_dir_all(&target).map_err(|_| unavailable("Could not open code cache"))?;
    let staged = base.join(format!("{key}-{}", uuid::Uuid::now_v7()));
    let host = url
        .host_str()
        .ok_or_else(|| unavailable("Git source has no host"))?;
    let resolved = match web::resolve_public(host, 443).await {
        Ok(addresses) => addresses,
        Err(error) => return latest_clone(&target, &key, Duration::ZERO).ok_or(error),
    };
    let address = resolved[0].ip();
    let address = if address.is_ipv6() {
        format!("[{address}]")
    } else {
        address.to_string()
    };
    let pin = format!("http.curloptResolve={host}:443:{address}");
    let null_device = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut command = tokio::process::Command::new("git");
    command
        .env_clear()
        .args([
            "-c",
            &format!("core.hooksPath={null_device}"),
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.symlinks=false",
            "-c",
            "http.followRedirects=false",
            "-c",
            &pin,
            "clone",
            "--depth",
            "1",
            "--single-branch",
            "--no-tags",
            "--no-recurse-submodules",
            "--quiet",
        ])
        .env("PATH", env::var_os("PATH").unwrap_or_default())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", null_device)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "https")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(root) = env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
    if !reference.is_empty() {
        command.args(["--branch", reference]);
    }
    if let Some(key) = researcher.config["tokenEnv"]
        .as_str()
        .filter(|name| valid_token_env(name))
    {
        if let Ok(token) = env::var(key) {
            if !token.is_empty() {
                command
                    .env("GIT_CONFIG_COUNT", "1")
                    .env("GIT_CONFIG_KEY_0", "http.extraHeader")
                    .env(
                        "GIT_CONFIG_VALUE_0",
                        format!(
                            "Authorization: Basic {}",
                            encode_basic(&format!("x-access-token:{token}"))
                        ),
                    );
            }
        }
    }
    let mut child = command
        .arg("--")
        .arg(url.as_str())
        .arg(&staged)
        .spawn()
        .map_err(|_| unavailable("Could not start Git"))?;
    let seconds = researcher.config["maxIndexSeconds"]
        .as_u64()
        .unwrap_or(120)
        .clamp(10, 600);
    let budget = researcher.config["maxRepoMB"]
        .as_u64()
        .unwrap_or(100)
        .clamp(1, 500)
        * 1024
        * 1024
        * 2;
    let new_path = target.join(uuid::Uuid::now_v7().to_string());
    let status=tokio::time::timeout(Duration::from_secs(seconds),async {
        loop {
            tokio::select! {
                outcome=child.wait()=>return outcome.is_ok_and(|status|status.success()),
                _=tokio::time::sleep(Duration::from_secs(2))=>{
                    let sample=staged.clone();
                    if tokio::task::spawn_blocking(move||too_large(&sample,budget)).await.unwrap_or(false){return false;}
                }
            }
        }
    }).await.unwrap_or(false);
    let _ = child.kill().await;
    if status && !too_large(&staged, budget) && fs::rename(&staged, &new_path).is_ok() {
        let root = target.clone();
        let current = new_path.clone();
        tokio::task::spawn_blocking(move || prune_clones(&root, &current));
        return Ok(new_path);
    }
    let _ = fs::remove_dir_all(staged);
    latest_clone(&target, &key, Duration::ZERO)
        .ok_or_else(|| unavailable("Could not clone Git source within configured limits"))
}

fn latest_clone(root: &Path, key: &str, max_age: Duration) -> Option<PathBuf> {
    if let Ok(entries) = fs::read_dir(root) {
        let newest = entries
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_type()
                    .is_ok_and(|kind| kind.is_dir() && !kind.is_symlink())
            })
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| uuid::Uuid::parse_str(name).is_ok())
            })
            .max_by_key(|entry| entry.file_name());
        if let Some(entry) = newest {
            let fresh = entry
                .metadata()
                .ok()
                .and_then(|meta| meta.modified().ok())
                .and_then(|time| time.elapsed().ok())
                .is_some_and(|age| age < max_age);
            return (fresh || max_age.is_zero()).then(|| entry.path());
        }
    }
    let root_is_repo =
        root.join(".git").is_dir() && root.file_name().is_some_and(|name| name == key);
    let age = root
        .metadata()
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.elapsed().ok());
    (root_is_repo && (max_age.is_zero() || age.is_some_and(|age| age < max_age)))
        .then(|| root.to_path_buf())
}

fn prune_clones(root: &Path, current: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path == current
            || !path.starts_with(root)
            || !entry
                .file_name()
                .to_str()
                .is_some_and(|name| uuid::Uuid::parse_str(name).is_ok())
            || !entry
                .file_type()
                .is_ok_and(|kind| kind.is_dir() && !kind.is_symlink())
        {
            continue;
        }
        let age = entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.elapsed().ok());
        if age.is_some_and(|age| age > Duration::from_secs(3600)) {
            let _ = fs::remove_dir_all(path);
        }
    }
}

fn too_large(root: &Path, budget: u64) -> bool {
    let mut pending = vec![root.to_owned()];
    let mut bytes = 0u64;
    while let Some(path) = pending.pop() {
        let Ok(entries) = fs::read_dir(path) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            if let Ok(kind) = entry.file_type() {
                if kind.is_dir() && !kind.is_symlink() {
                    pending.push(entry.path());
                } else if kind.is_file() {
                    bytes = bytes.saturating_add(entry.metadata().map_or(0, |meta| meta.len()));
                    if bytes > budget {
                        return true;
                    }
                }
            }
        }
    }
    false
}

pub(super) fn valid_token_env(name: &str) -> bool {
    name.strip_prefix("DUALCONTEXT_GIT_TOKEN")
        .is_some_and(|suffix| {
            suffix
                .bytes()
                .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == b'_')
        })
}

fn encode_basic(input: &str) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::new();
    for chunk in input.as_bytes().chunks(3) {
        let bytes = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let encoded = [
            bytes[0] >> 2,
            ((bytes[0] & 3) << 4) | (bytes[1] >> 4),
            ((bytes[1] & 15) << 2) | (bytes[2] >> 6),
            bytes[2] & 63,
        ];
        for (index, value) in encoded.into_iter().enumerate() {
            result.push(if index > chunk.len() {
                '='
            } else {
                char::from(ALPHABET[value as usize])
            });
        }
    }
    result
}
