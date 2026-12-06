//! Multi-Provider AI & Subscription Translation Engine + Local XUnity HTTP Bridge.
//!
//! Supports:
//! 1. **Subscription CLI Backends** (uses the user's logged-in subscription directly — no API key needed):
//!    - Claude Pro / Max via Claude Code CLI (`claude`)
//!    - ChatGPT Plus / Pro / Team via OpenAI Codex CLI (`codex`)
//!    - Google / Gemini Pro via Gemini CLI (`gemini`)
//!    - GitHub Copilot via Copilot CLI (`copilot`)
//! 2. **Local LLM / Subscription Proxy**:
//!    - Ollama (`http://127.0.0.1:11434/v1/chat/completions`)
//!    - OpenAI-Compatible Custom Endpoint (LM Studio, CLIProxyAPI, LiteLLM, DeepSeek, Groq, OpenRouter)
//! 3. **Direct API Keys**:
//!    - OpenAI API, Anthropic Messages API, Google Gemini API
//! 4. **Free / Zero-Setup**:
//!    - Google Translate free endpoint
//! 5. **Web Chat Prompt Pack** (Copy-paste JSON workflow for browser subscriptions ChatGPT/Claude/Gemini Web)
//! 6. **Local HTTP Translation Bridge (`127.0.0.1:<port>`)** for `XUnity.AutoTranslator` CustomTranslate.

#![allow(dead_code)]

use crate::models::{AiProviderKind, AiTranslatorConfig};
use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use reqwest::Client;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// ── Placeholder Protection ──────────────────────────────────────────────────

static RE_PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?x)
        \\[A-Za-z]+\[\d+\]        # RPG Maker \N[1], \C[2], \V[1], \I[3], \P[1]
        |\\[\{\}.|!\^><\$G\\nrt]  # RPG Maker control escapes & \n \r \t
        |%\(\w+\)[sdif]           # Python printf %(name)s
        |%\d*\$?[sdifuxX%]        # printf %s, %d, %1$s
        |%\d+                     # RPG Maker / UE %1, %2
        |\{[^{}\r\n]{1,36}\}      # {0}, {name}, {color=#fff}, {/color}, {b}, {w=0.5}
        |\[[^\[\]\r\n]{1,32}\]    # Ren'Py [var], BBCode [b], [/b]
        |</?[A-Za-z][A-Za-z0-9_=\#:.\s-]{0,40}> # HTML / Unity RichText tags <color=#fff>, <br>
        ",
    )
    .expect("valid placeholder regex")
});

static RE_RESTORE_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"@@\s*(\d+)\s*@@").expect("valid token regex"));

#[derive(Debug, Clone)]
pub struct ProtectedText {
    pub masked: String,
    pub tokens: Vec<String>,
}

/// Mask game engine control codes / tags as `@@0@@`, `@@1@@` before sending to AI/Google.
pub fn protect_placeholders(input: &str) -> ProtectedText {
    let mut tokens = Vec::new();
    let masked = RE_PLACEHOLDER
        .replace_all(input, |caps: &regex::Captures| {
            let idx = tokens.len();
            tokens.push(caps[0].to_string());
            format!("@@{idx}@@")
        })
        .into_owned();
    ProtectedText { masked, tokens }
}

/// Restore masked `@@0@@` tokens back to original game control codes.
pub fn restore_placeholders(translated: &str, tokens: &[String]) -> String {
    if tokens.is_empty() {
        return translated.to_string();
    }
    RE_RESTORE_TOKEN
        .replace_all(translated, |caps: &regex::Captures| {
            let idx: usize = caps[1].parse().unwrap_or(usize::MAX);
            tokens
                .get(idx)
                .cloned()
                .unwrap_or_else(|| caps[0].to_string())
        })
        .into_owned()
}

// ── Subscription CLI Discovery & Login Helper ───────────────────────────────

#[derive(Debug, Clone)]
pub struct DetectedCliStatus {
    pub provider: AiProviderKind,
    pub binary_name: &'static str,
    pub plan_label: &'static str,
    pub login_command: &'static str,
    pub install_hint: &'static str,
    pub resolved_path: Option<PathBuf>,
    pub version_text: Option<String>,
    pub installed: bool,
}

pub fn cli_metadata(
    provider: AiProviderKind,
) -> Option<(&'static str, &'static str, &'static str, &'static str)> {
    match provider {
        AiProviderKind::ClaudeSubCli => Some((
            "claude",
            "Claude Pro / Max",
            "claude login",
            "npm i -g @anthropic-ai/claude-code",
        )),
        AiProviderKind::ChatGptSubCli => Some((
            "codex",
            "ChatGPT Plus / Pro / Team",
            "codex login",
            "npm i -g @openai/codex",
        )),
        AiProviderKind::GeminiSubCli => Some((
            "gemini",
            "Google / Gemini Pro",
            "gemini",
            "npm i -g @google/gemini-cli",
        )),
        AiProviderKind::CopilotSubCli => Some((
            "copilot",
            "GitHub Copilot Pro",
            "copilot",
            "npm i -g @github/copilot",
        )),
        _ => None,
    }
}

/// Detect installed official subscription CLIs + Ollama on this Windows machine.
pub fn detect_installed_sub_clis(override_map: Option<(AiProviderKind, &str)>) -> Vec<DetectedCliStatus> {
    let mut out = Vec::new();
    for provider in AiProviderKind::SUBSCRIPTION_CLIS {
        let Some((bin, plan, login_cmd, install_hint)) = cli_metadata(provider) else {
            continue;
        };
        let ov = override_map
            .filter(|(p, _)| *p == provider)
            .map(|(_, s)| s)
            .unwrap_or("");
        let resolved = resolve_cli_binary(bin, ov);
        let probe = resolved.as_deref().map(probe_cli_version);
        let (installed, version_text) = match probe {
            Some((true, ver)) => (true, ver),
            Some((false, Some(err_hint))) => (false, Some(err_hint)),
            _ => (false, None),
        };
        out.push(DetectedCliStatus {
            provider,
            binary_name: bin,
            plan_label: plan,
            login_command: login_cmd,
            install_hint,
            installed,
            resolved_path: if installed { resolved } else { None },
            version_text,
        });
    }
    // Also detect Ollama CLI so user knows local LLM is ready
    let ollama_path = resolve_cli_binary("ollama", "");
    let ollama_probe = ollama_path.as_deref().map(probe_cli_version);
    let (ollama_ok, ollama_ver) = match ollama_probe {
        Some((true, ver)) => (true, ver),
        Some((false, Some(err_hint))) => (false, Some(err_hint)),
        _ => (false, None),
    };
    out.push(DetectedCliStatus {
        provider: AiProviderKind::OllamaLocal,
        binary_name: "ollama",
        plan_label: "Local LLM (Miễn phí offline)",
        login_command: "ollama pull qwen2.5:7b",
        install_hint: "https://ollama.com/download",
        installed: ollama_ok,
        resolved_path: if ollama_ok { ollama_path } else { None },
        version_text: ollama_ver,
    });
    out
}

pub fn resolve_cli_binary(bin_name: &str, override_path: &str) -> Option<PathBuf> {
    let ov = override_path.trim().trim_matches('"');
    if !ov.is_empty() {
        let p = PathBuf::from(ov);
        if p.is_file() {
            return Some(p);
        }
    }

    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        search_dirs.extend(std::env::split_paths(&path_var));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        search_dirs.push(PathBuf::from(appdata).join("npm"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let l = PathBuf::from(local);
        search_dirs.push(l.join("Programs").join("Ollama"));
        search_dirs.push(l.join("Microsoft").join("WinGet").join("Links"));
    }
    if let Some(home) = dirs::home_dir() {
        search_dirs.push(home.join(".local").join("bin"));
        search_dirs.push(home.join(".claude").join("local"));
        search_dirs.push(home.join(".cargo").join("bin"));
        search_dirs.push(home.join("AppData").join("Roaming").join("npm"));
    }

    let extensions = if cfg!(windows) {
        vec!["exe", "cmd", "bat", ""]
    } else {
        vec!["", "sh"]
    };

    for dir in search_dirs {
        for ext in &extensions {
            let candidate = if ext.is_empty() {
                dir.join(bin_name)
            } else {
                dir.join(format!("{bin_name}.{ext}"))
            };
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Probe CLI `--version` and verify it is genuinely installed (not a missing shim/stub like `copilot` on Windows).
fn probe_cli_version(path: &Path) -> (bool, Option<String>) {
    let mut cmd = build_hidden_command(path);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let Ok(output) = cmd.output() else {
        return (false, Some("Không thể khởi chạy công cụ CLI".to_string()));
    };
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let combined_lc = format!("{stdout}\n{stderr}").to_ascii_lowercase();

    // Detect shim wrappers that print "was not found" / "not installed" instead of real version
    if !output.status.success()
        || combined_lc.contains("was not found")
        || combined_lc.contains("not installed")
        || combined_lc.contains("is not recognized")
        || combined_lc.contains("cannot find")
    {
        return (
            false,
            Some("Chưa cài đặt gói CLI đầy đủ — bấm 'Cài đặt' để thiết lập".to_string()),
        );
    }

    let txt = if !stdout.trim().is_empty() {
        stdout
    } else {
        stderr
    };
    let line = txt
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|s| s.chars().take(48).collect::<String>());
    (true, line)
}

fn build_hidden_command(exe_path: &Path) -> Command {
    let is_batch = exe_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
        .unwrap_or(false);

    let mut cmd = if cfg!(windows) && is_batch {
        let mut c = Command::new("cmd.exe");
        c.arg("/C").arg(exe_path);
        c
    } else {
        Command::new(exe_path)
    };

    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Launch an interactive PowerShell window so the user can sign in to their official subscription CLI
/// (e.g. `claude login`, `codex login`, `gemini`, `copilot`).
pub fn launch_sub_cli_login_terminal(provider: AiProviderKind) -> Result<()> {
    let Some((bin, _plan, login_cmd, install_hint)) = cli_metadata(provider) else {
        if provider == AiProviderKind::OllamaLocal {
            let script = "Write-Host 'Cai dat hoac tai model Ollama:' -ForegroundColor Cyan; Write-Host '  ollama pull qwen2.5:7b' -ForegroundColor Yellow; ollama pull qwen2.5:7b";
            Command::new("powershell.exe")
                .args(["-NoExit", "-Command", script])
                .spawn()
                .context("Không thể mở PowerShell")?;
            return Ok(());
        }
        bail!("Nguồn này không dùng CLI đăng nhập.");
    };

    let installed = resolve_cli_binary(bin, "").is_some();
    let script = if installed {
        format!(
            "Write-Host '=== GameVault: Dang nhap tai khoan Subscription ({bin}) ===' -ForegroundColor Cyan; {login_cmd}"
        )
    } else {
        format!(
            "Write-Host 'Chua tim thay lenh `{bin}` tren may.' -ForegroundColor Yellow; Write-Host 'Cai dat nhanh bang lenh:' -ForegroundColor Cyan; Write-Host '  {install_hint}' -ForegroundColor Green; Write-Host 'Sau khi cai xong, chay: {login_cmd}' -ForegroundColor White"
        )
    };

    Command::new("powershell.exe")
        .args(["-NoExit", "-Command", &script])
        .spawn()
        .context("Không thể mở cửa sổ PowerShell đăng nhập")?;
    Ok(())
}

// ── Prompt Construction & JSON Response Parsing ─────────────────────────────

pub fn build_translation_system_prompt(cfg: &AiTranslatorConfig) -> String {
    let src = if cfg.source_lang.trim().is_empty() || cfg.source_lang.eq_ignore_ascii_case("auto") {
        "ngôn ngữ gốc (tự nhận diện)".to_string()
    } else {
        cfg.source_lang.trim().to_string()
    };

    let mut prompt = format!(
        "Bạn là dịch giả game PC chuyên nghiệp, dịch từ {src} sang Tiếng Việt.\n\
         Quy tắc BẮT BUỘC:\n\
         1. {tone}\n\
         2. GIỮ NGUYÊN TUYỆT ĐỐI mọi mã token dạng @@0@@, @@1@@, @@2@@... (không xóa, không đổi số, không dịch).\n\
         3. Giữ nguyên xuống dòng (\\n) hợp lý, độ dài gọn vừa khung thoại game.\n\
         4. Chỉ trả về DUY NHẤT một JSON object hợp lệ khớp chính xác mọi key số (\"0\", \"1\", ...), KHÔNG kèm lời giải thích hay markdown.",
        tone = cfg.tone.prompt_hint()
    );

    let glossary = cfg.glossary.trim();
    if !glossary.is_empty() {
        prompt.push_str("\n\nTừ điển thuật ngữ / tên riêng cần tuân thủ:\n");
        for line in glossary.lines().take(60) {
            let l = line.trim();
            if !l.is_empty() {
                prompt.push_str("- ");
                prompt.push_str(l);
                prompt.push('\n');
            }
        }
    }
    prompt
}

fn build_batch_json_payload(masked_items: &[String]) -> String {
    let mut map = BTreeMap::new();
    for (i, s) in masked_items.iter().enumerate() {
        map.insert(i.to_string(), s.as_str());
    }
    serde_json::to_string_pretty(&map).unwrap_or_else(|_| "{}".to_string())
}

/// Build a ready-to-paste prompt for users with browser-only subscriptions (ChatGPT Web / Claude Web / Gemini Web).
pub fn build_web_prompt_pack(
    originals: &[String],
    cfg: &AiTranslatorConfig,
) -> (String, Vec<ProtectedText>) {
    let protected: Vec<ProtectedText> = originals.iter().map(|s| protect_placeholders(s)).collect();
    let masked: Vec<String> = protected.iter().map(|p| p.masked.clone()).collect();
    let sys = build_translation_system_prompt(cfg);
    let payload = build_batch_json_payload(&masked);
    let full = format!(
        "{sys}\n\nHãy dịch JSON sau sang Tiếng Việt và trả lại đúng JSON object tương ứng:\n```json\n{payload}\n```"
    );
    (full, protected)
}

/// Parse translated JSON object returned by AI (or pasted back from Web Chat) and restore placeholders.
pub fn parse_batch_json_response(
    raw: &str,
    protected: &[ProtectedText],
) -> Result<Vec<Option<String>>> {
    let cleaned = extract_json_object_slice(raw)
        .ok_or_else(|| anyhow!("AI không trả về JSON hợp lệ. Đầu ra: {}", preview_snip(raw, 200)))?;

    let val: Value = serde_json::from_str(cleaned)
        .with_context(|| format!("Lỗi parse JSON từ AI: {}", preview_snip(cleaned, 200)))?;

    let mut results = vec![None; protected.len()];
    if let Some(obj) = val.as_object() {
        for (idx, p) in protected.iter().enumerate() {
            let key = idx.to_string();
            if let Some(v) = obj.get(&key).and_then(|v| v.as_str()) {
                results[idx] = Some(restore_placeholders(v, &p.tokens));
            }
        }
        return Ok(results);
    }

    if let Some(arr) = val.as_array() {
        for (idx, p) in protected.iter().enumerate() {
            if let Some(v) = arr.get(idx).and_then(|v| v.as_str()) {
                results[idx] = Some(restore_placeholders(v, &p.tokens));
            }
        }
        return Ok(results);
    }

    bail!("JSON trả về không phải object hoặc mảng chuỗi")
}

fn extract_json_object_slice(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    // Strip markdown fences if present
    let inner = if let Some(start_fence) = trimmed.find("```") {
        let after = &trimmed[start_fence + 3..];
        let body = after
            .strip_prefix("json")
            .or_else(|| after.strip_prefix("JSON"))
            .unwrap_or(after);
        if let Some(end_fence) = body.rfind("```") {
            body[..end_fence].trim()
        } else {
            body.trim()
        }
    } else {
        trimmed
    };

    if let (Some(a), Some(b)) = (inner.find('{'), inner.rfind('}')) {
        if a < b {
            return Some(&inner[a..=b]);
        }
    }
    if let (Some(a), Some(b)) = (inner.find('['), inner.rfind(']')) {
        if a < b {
            return Some(&inner[a..=b]);
        }
    }
    None
}

fn preview_snip(s: &str, max_chars: usize) -> String {
    let one_line: String = s.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    one_line.chars().take(max_chars).collect()
}

// ── Core Multi-Provider Translation API ─────────────────────────────────────

/// Translate a batch of game strings to Vietnamese using the configured provider
/// (Subscription CLI, Ollama/Sub Proxy, API Key, or Google Free).
pub async fn translate_batch(
    client: &Client,
    cfg: &AiTranslatorConfig,
    texts: &[String],
) -> Result<Vec<String>> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }

    let protected: Vec<ProtectedText> = texts.iter().map(|s| protect_placeholders(s)).collect();
    let masked: Vec<String> = protected.iter().map(|p| p.masked.clone()).collect();

    if cfg.provider == AiProviderKind::GoogleFree {
        let mut out = Vec::with_capacity(texts.len());
        for (orig, p) in texts.iter().zip(protected.iter()) {
            if p.masked.trim().is_empty() {
                out.push(orig.clone());
                continue;
            }
            let translated =
                google_translate_free_one(client, &p.masked, &cfg.source_lang, "vi").await?;
            out.push(restore_placeholders(&translated, &p.tokens));
        }
        return Ok(out);
    }

    let sys_prompt = build_translation_system_prompt(cfg);
    let user_payload = build_batch_json_payload(&masked);
    let raw_response = match cfg.provider {
        AiProviderKind::ClaudeSubCli
        | AiProviderKind::ChatGptSubCli
        | AiProviderKind::GeminiSubCli
        | AiProviderKind::CopilotSubCli => {
            let cfg_c = cfg.clone();
            let sys_c = sys_prompt.clone();
            let usr_c = user_payload.clone();
            tokio::task::spawn_blocking(move || invoke_subscription_cli(&cfg_c, &sys_c, &usr_c))
                .await
                .context("Sub CLI task join error")??
        }
        AiProviderKind::OllamaLocal | AiProviderKind::OpenAiCompatible | AiProviderKind::OpenAiApi => {
            call_openai_compatible(client, cfg, &sys_prompt, &user_payload).await?
        }
        AiProviderKind::AnthropicApi => {
            call_anthropic_api(client, cfg, &sys_prompt, &user_payload).await?
        }
        AiProviderKind::GeminiApi => {
            call_gemini_api(client, cfg, &sys_prompt, &user_payload).await?
        }
        AiProviderKind::GoogleFree => unreachable!(),
    };

    let parsed = parse_batch_json_response(&raw_response, &protected)?;
    let mut final_out = Vec::with_capacity(texts.len());
    for (idx, opt) in parsed.into_iter().enumerate() {
        match opt {
            Some(v) if !v.trim().is_empty() => final_out.push(v),
            _ => final_out.push(texts[idx].clone()),
        }
    }
    Ok(final_out)
}

/// Quick connection & sample translation test for the Settings/AI Hub page.
pub async fn test_provider_connection(
    client: &Client,
    cfg: &AiTranslatorConfig,
    sample_text: &str,
) -> Result<String> {
    let sample = if sample_text.trim().is_empty() {
        "Welcome, traveler! Press [E] to speak with \\N[1] and receive 500 Gold."
    } else {
        sample_text.trim()
    };
    let out = translate_batch(client, cfg, &[sample.to_string()]).await?;
    Ok(out.into_iter().next().unwrap_or_default())
}

// ── Subscription CLI Executor ───────────────────────────────────────────────

fn invoke_subscription_cli(
    cfg: &AiTranslatorConfig,
    system_prompt: &str,
    user_json: &str,
) -> Result<String> {
    let (bin_name, plan_label, login_cmd, _) = cli_metadata(cfg.provider)
        .ok_or_else(|| anyhow!("Provider không phải Subscription CLI"))?;

    let exe = resolve_cli_binary(bin_name, &cfg.cli_path_override).ok_or_else(|| {
        anyhow!(
            "Chưa tìm thấy `{bin_name}` trên máy ({plan_label}). Hãy cài đặt và chạy `{login_cmd}` hoặc chỉ định đường dẫn CLI."
        )
    })?;

    let combined_prompt = format!(
        "{system_prompt}\n\nDịch JSON object sau sang Tiếng Việt (chỉ trả về JSON object thuần):\n{user_json}\n"
    );
    let model = cfg.model.trim();

    match cfg.provider {
        AiProviderKind::ClaudeSubCli => {
            let mut cmd = build_hidden_command(&exe);
            cmd.arg("-p").arg("--output-format").arg("text");
            if !model.is_empty() {
                cmd.arg("--model").arg(model);
            }
            run_cli_with_stdin(cmd, &combined_prompt, "Claude Sub CLI")
        }
        AiProviderKind::ChatGptSubCli => {
            // `codex exec - --skip-git-repo-check --output-last-message <tmp>` reads prompt cleanly from stdin
            let tmp_out = std::env::temp_dir().join(format!(
                "gv_codex_{}_{}.txt",
                std::process::id(),
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
            ));
            let mut cmd = build_hidden_command(&exe);
            cmd.arg("exec")
                .arg("--skip-git-repo-check")
                .arg("--output-last-message")
                .arg(&tmp_out);
            if !model.is_empty() {
                cmd.arg("-m").arg(model);
            }
            cmd.arg("-");
            let stdout_res = run_cli_with_stdin(cmd, &combined_prompt, "ChatGPT Codex Sub CLI");
            let file_text = std::fs::read_to_string(&tmp_out).ok();
            let _ = std::fs::remove_file(&tmp_out);
            if let Some(txt) = file_text.filter(|s| !s.trim().is_empty()) {
                return Ok(txt);
            }
            stdout_res
        }
        AiProviderKind::GeminiSubCli => {
            let mut cmd = build_hidden_command(&exe);
            if !model.is_empty() {
                cmd.arg("-m").arg(model);
            }
            cmd.arg("-p").arg(
                "Translate the JSON object from stdin to Vietnamese following the instructions on stdin. Output ONLY raw JSON.",
            );
            run_cli_with_stdin(cmd, &combined_prompt, "Gemini Sub CLI")
        }
        AiProviderKind::CopilotSubCli => {
            let mut cmd = build_hidden_command(&exe);
            if !model.is_empty() {
                cmd.arg("--model").arg(model);
            }
            cmd.arg("-p").arg(
                "Translate the JSON provided on stdin to Vietnamese following its instructions. Output ONLY raw JSON.",
            );
            run_cli_with_stdin(cmd, &combined_prompt, "GitHub Copilot Sub CLI")
        }
        _ => bail!("Không phải Subscription CLI"),
    }
}

fn run_cli_with_stdin(mut cmd: Command, stdin_payload: &str, label: &str) -> Result<String> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .with_context(|| format!("Không thể khởi chạy {label}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stdin_payload.as_bytes())
            .with_context(|| format!("Lỗi ghi dữ liệu vào {label}"))?;
    }

    let output = child
        .wait_with_output()
        .with_context(|| format!("Lỗi chờ phản hồi từ {label}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if !output.status.success() {
        let detail = if !stderr.is_empty() {
            preview_snip(&stderr, 260)
        } else {
            preview_snip(&stdout, 260)
        };
        bail!("{label} lỗi ({}): {detail}", output.status);
    }

    if stdout.is_empty() {
        bail!("{label} không trả về nội dung nào (kiểm tra đăng nhập tài khoản Sub).");
    }
    Ok(stdout)
}

// ── HTTP API Providers ──────────────────────────────────────────────────────

async fn call_openai_compatible(
    client: &Client,
    cfg: &AiTranslatorConfig,
    system_prompt: &str,
    user_json: &str,
) -> Result<String> {
    let mut url = cfg.endpoint_url.trim().to_string();
    if url.is_empty() {
        url = cfg.provider.default_endpoint().to_string();
    }
    if !url.ends_with("/chat/completions") && !url.contains("/completions") {
        url = format!("{}/v1/chat/completions", url.trim_end_matches('/'));
    }

    let model = if cfg.model.trim().is_empty() {
        cfg.provider.default_model().to_string()
    } else {
        cfg.model.trim().to_string()
    };

    if cfg.provider == AiProviderKind::OpenAiApi && cfg.api_key.trim().is_empty() {
        bail!("Vui lòng nhập OpenAI API Key hoặc chuyển sang chế độ ChatGPT Sub (Codex CLI).");
    }

    let body = json!({
        "model": model,
        "temperature": 0.25,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_json }
        ]
    });

    let mut req = client
        .post(&url)
        .timeout(Duration::from_secs(90))
        .json(&body);
    if !cfg.api_key.trim().is_empty() {
        req = req.bearer_auth(cfg.api_key.trim());
    }

    let resp = req
        .send()
        .await
        .with_context(|| format!("Không kết nối được tới {url}"))?;
    let status = resp.status();
    let txt = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("API trả về lỗi HTTP {status}: {}", preview_snip(&txt, 240));
    }

    let v: Value = serde_json::from_str(&txt).context("Phản hồi JSON không hợp lệ")?;
    let content = v
        .pointer("/choices/0/message/content")
        .and_then(|c| c.as_str())
        .ok_or_else(|| anyhow!("Không thấy `choices[0].message.content` trong phản hồi"))?;
    Ok(content.to_string())
}

async fn call_anthropic_api(
    client: &Client,
    cfg: &AiTranslatorConfig,
    system_prompt: &str,
    user_json: &str,
) -> Result<String> {
    if cfg.api_key.trim().is_empty() {
        bail!("Vui lòng nhập Anthropic API Key hoặc dùng Claude Pro/Max (Sub CLI).");
    }
    let url = if cfg.endpoint_url.trim().is_empty()
        || !cfg.endpoint_url.contains("anthropic")
    {
        "https://api.anthropic.com/v1/messages".to_string()
    } else {
        cfg.endpoint_url.trim().to_string()
    };
    let model = if cfg.model.trim().is_empty() {
        cfg.provider.default_model().to_string()
    } else {
        cfg.model.trim().to_string()
    };

    let body = json!({
        "model": model,
        "max_tokens": 4096,
        "temperature": 0.25,
        "system": system_prompt,
        "messages": [
            { "role": "user", "content": user_json }
        ]
    });

    let resp = client
        .post(&url)
        .timeout(Duration::from_secs(90))
        .header("x-api-key", cfg.api_key.trim())
        .header("anthropic-version", "2023-06-01")
        .json(&body)
        .send()
        .await
        .context("Không kết nối được tới Anthropic API")?;
    let status = resp.status();
    let txt = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("Anthropic API lỗi {status}: {}", preview_snip(&txt, 240));
    }

    let v: Value = serde_json::from_str(&txt).context("Phản hồi Anthropic không hợp lệ")?;
    let content = v
        .pointer("/content/0/text")
        .and_then(|c| c.as_str())
        .ok_or_else(|| anyhow!("Không thấy nội dung dịch trong phản hồi Anthropic"))?;
    Ok(content.to_string())
}

async fn call_gemini_api(
    client: &Client,
    cfg: &AiTranslatorConfig,
    system_prompt: &str,
    user_json: &str,
) -> Result<String> {
    if cfg.api_key.trim().is_empty() {
        bail!("Vui lòng nhập Gemini API Key hoặc dùng Gemini Pro (Sub CLI).");
    }
    let model = if cfg.model.trim().is_empty() {
        cfg.provider.default_model().to_string()
    } else {
        cfg.model.trim().to_string()
    };
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent?key={}",
        urlencoding::encode(cfg.api_key.trim())
    );
    let body = json!({
        "systemInstruction": { "parts": [{ "text": system_prompt }] },
        "contents": [{ "role": "user", "parts": [{ "text": user_json }] }],
        "generationConfig": { "temperature": 0.25 }
    });

    let resp = client
        .post(&url)
        .timeout(Duration::from_secs(90))
        .json(&body)
        .send()
        .await
        .context("Không kết nối được tới Gemini API")?;
    let status = resp.status();
    let txt = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("Gemini API lỗi {status}: {}", preview_snip(&txt, 240));
    }

    let v: Value = serde_json::from_str(&txt).context("Phản hồi Gemini không hợp lệ")?;
    let content = v
        .pointer("/candidates/0/content/parts/0/text")
        .and_then(|c| c.as_str())
        .ok_or_else(|| anyhow!("Không thấy nội dung dịch từ Gemini API"))?;
    Ok(content.to_string())
}

async fn google_translate_free_one(
    client: &Client,
    text: &str,
    source_lang: &str,
    target_lang: &str,
) -> Result<String> {
    let sl = if source_lang.trim().is_empty() {
        "auto"
    } else {
        source_lang.trim()
    };
    let url = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl={}&tl={}&dt=t&q={}",
        urlencoding::encode(sl),
        urlencoding::encode(target_lang),
        urlencoding::encode(text)
    );
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .context("Không kết nối được tới Google Translate")?;
    let status = resp.status();
    let txt = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("Google Translate lỗi HTTP {status}");
    }
    let v: Value = serde_json::from_str(&txt).context("Phản hồi Google Translate lỗi")?;
    let mut out = String::new();
    if let Some(segs) = v.get(0).and_then(|a| a.as_array()) {
        for seg in segs {
            if let Some(part) = seg.get(0).and_then(|s| s.as_str()) {
                out.push_str(part);
            }
        }
    }
    if out.is_empty() {
        Ok(text.to_string())
    } else {
        Ok(out)
    }
}

// ── GameVault Local HTTP Translation Bridge (for XUnity.AutoTranslator) ─────

pub struct LocalBridgeStats {
    pub running: bool,
    pub port: u16,
    pub total_requests: u64,
    pub cache_hits: u64,
    pub last_error: Option<String>,
}

pub struct LocalBridgeHandle {
    pub port: u16,
    running: Arc<AtomicBool>,
    total_requests: Arc<AtomicU64>,
    cache_hits: Arc<AtomicU64>,
    last_error: Arc<Mutex<Option<String>>>,
    config: Arc<RwLock<AiTranslatorConfig>>,
    cache: Arc<Mutex<HashMap<String, String>>>,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

impl LocalBridgeHandle {
    pub fn start(
        rt: &Runtime,
        client: Client,
        initial_config: AiTranslatorConfig,
    ) -> Result<Self> {
        let port = if initial_config.bridge_port < 1024 {
            18765
        } else {
            initial_config.bridge_port
        };
        let addr = format!("127.0.0.1:{port}");
        let std_listener = std::net::TcpListener::bind(&addr)
            .with_context(|| format!("Không thể mở cổng {addr} (cổng đang bị ứng dụng khác dùng)"))?;
        std_listener.set_nonblocking(true)?;

        let running = Arc::new(AtomicBool::new(true));
        let total_requests = Arc::new(AtomicU64::new(0));
        let cache_hits = Arc::new(AtomicU64::new(0));
        let last_error = Arc::new(Mutex::new(None));
        let config = Arc::new(RwLock::new(initial_config));
        let cache = Arc::new(Mutex::new(HashMap::<String, String>::new()));
        let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();

        let running_bg = running.clone();
        let total_bg = total_requests.clone();
        let hits_bg = cache_hits.clone();
        let err_bg = last_error.clone();
        let cfg_bg = config.clone();
        let cache_bg = cache.clone();

        rt.spawn(async move {
            let Ok(listener) = TcpListener::from_std(std_listener) else {
                running_bg.store(false, Ordering::SeqCst);
                return;
            };

            loop {
                tokio::select! {
                    _ = &mut rx => {
                        break;
                    }
                    accept_res = listener.accept() => {
                        let Ok((mut stream, _)) = accept_res else {
                            continue;
                        };
                        let client_c = client.clone();
                        let total_c = total_bg.clone();
                        let hits_c = hits_bg.clone();
                        let err_c = err_bg.clone();
                        let cfg_c = cfg_bg.clone();
                        let cache_c = cache_bg.clone();
                        tokio::spawn(async move {
                            let _ = handle_bridge_connection(
                                &mut stream,
                                &client_c,
                                &cfg_c,
                                &cache_c,
                                &total_c,
                                &hits_c,
                                &err_c,
                            )
                            .await;
                        });
                    }
                }
            }
            running_bg.store(false, Ordering::SeqCst);
        });

        Ok(Self {
            port,
            running,
            total_requests,
            cache_hits,
            last_error,
            config,
            cache,
            shutdown_tx: Some(tx),
        })
    }

    pub fn update_config(&self, new_cfg: AiTranslatorConfig) {
        if let Ok(mut guard) = self.config.write() {
            *guard = new_cfg;
        }
    }

    pub fn clear_cache(&self) {
        if let Ok(mut guard) = self.cache.lock() {
            guard.clear();
        }
    }

    pub fn stats(&self) -> LocalBridgeStats {
        LocalBridgeStats {
            running: self.running.load(Ordering::SeqCst),
            port: self.port,
            total_requests: self.total_requests.load(Ordering::Relaxed),
            cache_hits: self.cache_hits.load(Ordering::Relaxed),
            last_error: self.last_error.lock().ok().and_then(|g| g.clone()),
        }
    }

    pub fn endpoint_url(&self) -> String {
        format!("http://127.0.0.1:{}/translate", self.port)
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        self.running.store(false, Ordering::SeqCst);
    }
}

impl Drop for LocalBridgeHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn handle_bridge_connection(
    stream: &mut tokio::net::TcpStream,
    client: &Client,
    cfg_lock: &RwLock<AiTranslatorConfig>,
    cache_lock: &Mutex<HashMap<String, String>>,
    total_requests: &AtomicU64,
    cache_hits: &AtomicU64,
    last_error: &Mutex<Option<String>>,
) -> Result<()> {
    let mut buf = vec![0u8; 65536];
    let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buf))
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or(0);
    if n == 0 {
        return Ok(());
    }
    let raw = String::from_utf8_lossy(&buf[..n]);
    let mut lines = raw.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let target = parts.next().unwrap_or("/");

    if target.starts_with("/health") {
        let body = format!(
            "{{\"status\":\"ok\",\"requests\":{},\"cache_hits\":{}}}",
            total_requests.load(Ordering::Relaxed),
            cache_hits.load(Ordering::Relaxed)
        );
        write_http_response(stream, "200 OK", "application/json; charset=utf-8", &body).await?;
        return Ok(());
    }

    // Parse text from query string (`?from=en&to=vi&text=...`) or POST body
    let body_str = raw
        .split_once("\r\n\r\n")
        .map(|(_, b)| b)
        .or_else(|| raw.split_once("\n\n").map(|(_, b)| b))
        .unwrap_or("");

    let text = extract_bridge_text(method, target, body_str);
    if text.trim().is_empty() {
        write_http_response(stream, "200 OK", "text/plain; charset=utf-8", "").await?;
        return Ok(());
    }

    total_requests.fetch_add(1, Ordering::Relaxed);

    let cached_hit = cache_lock
        .lock()
        .ok()
        .and_then(|guard| guard.get(&text).cloned());
    if let Some(cached) = cached_hit {
        cache_hits.fetch_add(1, Ordering::Relaxed);
        write_http_response(stream, "200 OK", "text/plain; charset=utf-8", &cached).await?;
        return Ok(());
    }

    let cfg = cfg_lock
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();

    match translate_batch(client, &cfg, &[text.clone()]).await {
        Ok(mut res) => {
            let translated = res.pop().unwrap_or_else(|| text.clone());
            if let Ok(mut guard) = cache_lock.lock() {
                if guard.len() > 8000 {
                    guard.clear();
                }
                guard.insert(text, translated.clone());
            }
            if let Ok(mut err_g) = last_error.lock() {
                *err_g = None;
            }
            write_http_response(stream, "200 OK", "text/plain; charset=utf-8", &translated).await?;
        }
        Err(e) => {
            if let Ok(mut err_g) = last_error.lock() {
                *err_g = Some(e.to_string());
            }
            write_http_response(stream, "500 Internal Server Error", "text/plain; charset=utf-8", &e.to_string()).await?;
        }
    }
    Ok(())
}

fn extract_bridge_text(method: &str, target: &str, body: &str) -> String {
    // 1. Check query string first (XUnity CustomTranslate sends GET ?from=..&to=..&text=..)
    if let Some((_, qs)) = target.split_once('?') {
        if let Some(t) = parse_form_param(qs, "text") {
            return t;
        }
    }
    // 2. POST body (JSON {"text": "..."} or form-urlencoded `text=...` or raw text)
    if method.eq_ignore_ascii_case("POST") {
        let trimmed = body.trim();
        if trimmed.starts_with('{') {
            if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
                if let Some(t) = v.get("text").and_then(|x| x.as_str()) {
                    return t.to_string();
                }
            }
        }
        if let Some(t) = parse_form_param(trimmed, "text") {
            return t;
        }
        return trimmed.to_string();
    }
    String::new()
}

fn parse_form_param(qs: &str, key: &str) -> Option<String> {
    for pair in qs.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                let plus_fixed = v.replace('+', " ");
                return urlencoding::decode(&plus_fixed)
                    .ok()
                    .map(|c| c.into_owned())
                    .or(Some(plus_fixed));
            }
        }
    }
    None
}

async fn write_http_response(
    stream: &mut tokio::net::TcpStream,
    status: &str,
    content_type: &str,
    body: &str,
) -> Result<()> {
    let bytes = body.as_bytes();
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(bytes).await?;
    stream.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_protect_and_restore_roundtrip() {
        let src = r"Hello \N[1]! You gained \C[2]500\C[0] Gold and {item_name} <color=#ff0>[OK]</color>.";
        let p = protect_placeholders(src);
        assert!(p.tokens.len() >= 6);
        assert!(!p.masked.contains(r"\N[1]"));
        assert!(!p.masked.contains("{item_name}"));

        // Simulate AI translating text around placeholders and adding whitespace inside one token
        let fake_vi = p
            .masked
            .replace("Hello", "Xin chào")
            .replace("You gained", "Bạn nhận được")
            .replace("@@0@@", "@@ 0 @@");
        let restored = restore_placeholders(&fake_vi, &p.tokens);
        assert!(restored.contains(r"Xin chào \N[1]!"));
        assert!(restored.contains("{item_name}"));
        assert!(restored.contains("<color=#ff0>[OK]</color>"));
    }

    #[test]
    fn parses_fenced_and_prose_wrapped_json() {
        let p = vec![
            protect_placeholders(r"Hi \N[1]"),
            protect_placeholders("Press {key}"),
        ];
        let raw = "Dưới đây là bản dịch:\n```json\n{\n  \"0\": \"Chào @@0@@\",\n  \"1\": \"Nhấn @@0@@\"\n}\n```";
        let out = parse_batch_json_response(raw, &p).unwrap();
        assert_eq!(out[0].as_deref(), Some(r"Chào \N[1]"));
        assert_eq!(out[1].as_deref(), Some("Nhấn {key}"));
    }

    #[test]
    fn extracts_xunity_bridge_query() {
        let text = extract_bridge_text(
            "GET",
            "/translate?from=en&to=vi&text=Hello+World%21",
            "",
        );
        assert_eq!(text, "Hello World!");
    }
}
