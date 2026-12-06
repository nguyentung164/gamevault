//! "Studio Tự Việt hóa" (Engine scan → 4-step guided workflow: Phân tích → Chọn cách → Dịch thử →
//! Chơi thử, 1-Click Unity Auto-Translator, built-in AI/Sub file translator with bilingual preview,
//! Patch rollback) and the shared `⚡ Động cơ dịch` AI engine panel (slide-over drawer + AiHub page).

use crate::models::{AiProviderKind, GameEntry, TranslationTone};
use crate::themes::card_hairline_border;
use crate::ui::{GameVaultApp, VietHoaSubTab};
use crate::ui_sections::render_game_mini_banner;
use crate::viethoa_patch::{InstalledPatchRecord, patch_update_conflict_warning};
use crate::viethoa_tech::{
    BinaryArch, FeasibilityLevel, FontRisk, GameEngineKind, GameTechProfile,
};
use crate::viethoa_unity::UnityAutoEndpoint;
use chrono::Local;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    input::Input,
    progress::Progress,
    spinner::Spinner,
};
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div,
    prelude::FluentBuilder as _, px,
};
use std::collections::HashMap;

const STUDIO_MAX_W: f32 = 1240.;

const ADVANCED_PROVIDERS: [AiProviderKind; 5] = [
    AiProviderKind::OllamaLocal,
    AiProviderKind::OpenAiCompatible,
    AiProviderKind::OpenAiApi,
    AiProviderKind::AnthropicApi,
    AiProviderKind::GeminiApi,
];

fn lab_card(cx: &Context<GameVaultApp>, dark: bool) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_xl()
        .bg(cx.theme().group_box)
        .border_1()
        .border_color(card_hairline_border(dark))
        .shadow_xs()
}

fn studio_frame(el: impl IntoElement) -> AnyElement {
    div()
        .w_full()
        .max_w(px(STUDIO_MAX_W))
        .mx_auto()
        .child(el)
        .into_any_element()
}

fn feasibility_color(level: FeasibilityLevel, cx: &Context<GameVaultApp>) -> Hsla {
    match level {
        FeasibilityLevel::DirectTranslatable => cx.theme().success,
        FeasibilityLevel::AutoTranslateReady => cx.theme().info,
        FeasibilityLevel::ToolRequired => cx.theme().warning,
        FeasibilityLevel::ProtectedOrHard => cx.theme().danger,
    }
}

fn font_risk_color(risk: FontRisk, cx: &Context<GameVaultApp>) -> Hsla {
    match risk {
        FontRisk::Low => cx.theme().success,
        FontRisk::Medium => cx.theme().warning,
        FontRisk::High => cx.theme().danger,
    }
}

fn format_short_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let cut: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{}…", cut.trim_end())
    }
}

/// Engine family used by the compact engine filter (Unity / Unreal / RPG Maker / Ren'Py / Godot).
fn engine_family(e: GameEngineKind) -> Option<u8> {
    match e {
        GameEngineKind::UnityMono | GameEngineKind::UnityIl2Cpp => Some(1),
        GameEngineKind::Unreal4 | GameEngineKind::Unreal5 => Some(2),
        GameEngineKind::RpgMakerMv
        | GameEngineKind::RpgMakerMz
        | GameEngineKind::RpgMakerVxAce
        | GameEngineKind::RpgMakerXp => Some(3),
        GameEngineKind::RenPy => Some(4),
        GameEngineKind::Godot3 | GameEngineKind::Godot4 => Some(5),
        _ => None,
    }
}

fn engine_filter_matches(filter: GameEngineKind, e: GameEngineKind) -> bool {
    match (engine_family(filter), engine_family(e)) {
        (Some(a), Some(b)) => a == b,
        _ => filter == e,
    }
}

fn tone_short_label(t: TranslationTone) -> &'static str {
    match t {
        TranslationTone::Auto => "Tự động",
        TranslationTone::Modern => "Hiện đại",
        TranslationTone::Fantasy => "Huyền huyễn",
        TranslationTone::Wuxia => "Kiếm hiệp",
        TranslationTone::SciFi => "Sci-Fi",
        TranslationTone::VisualNovel => "Visual Novel",
    }
}

fn sub_plan_name(p: AiProviderKind) -> &'static str {
    match p {
        AiProviderKind::ClaudeSubCli => "Claude Pro/Max",
        AiProviderKind::ChatGptSubCli => "ChatGPT Plus/Pro",
        AiProviderKind::GeminiSubCli => "Gemini Pro",
        AiProviderKind::CopilotSubCli => "GitHub Copilot",
        other => other.label(),
    }
}

fn sub_binary_fallback(p: AiProviderKind) -> &'static str {
    match p {
        AiProviderKind::ClaudeSubCli => "claude",
        AiProviderKind::ChatGptSubCli => "codex",
        AiProviderKind::GeminiSubCli => "gemini",
        AiProviderKind::CopilotSubCli => "copilot",
        AiProviderKind::OllamaLocal => "ollama",
        _ => "",
    }
}

fn split_rel_path(rel: &str) -> (String, String) {
    match rel.rsplit_once(['/', '\\']) {
        Some((dir, name)) => (name.to_string(), dir.to_string()),
        None => (rel.to_string(), String::new()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KpiFilter {
    All,
    Direct,
    Auto,
    Hard,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VerdictTone {
    Good,
    Danger,
    Normal,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AiRowAction {
    None,
    Login(&'static str),
    Scan,
}

/// One short, specific verdict line per game (no more identical "Dễ • Tự dịch" badges).
fn verdict_line(prof: &GameTechProfile, has_managed: bool) -> (String, VerdictTone) {
    if has_managed {
        return (
            "Đã cài Patch VH · khôi phục gốc 1-click".to_string(),
            VerdictTone::Good,
        );
    }
    if prof.mod_loaders.has_xunity_autotranslator {
        return (
            "Auto-Translator đã cài · vào game là dịch".to_string(),
            VerdictTone::Good,
        );
    }
    if prof.has_vietnamese_builtin {
        return (
            "Có sẵn Tiếng Việt trong game".to_string(),
            VerdictTone::Good,
        );
    }
    if let Some(first) = prof.protections.first() {
        return (
            format!("Anti-Cheat {first} · không hook DLL"),
            VerdictTone::Danger,
        );
    }
    let n = prof.translatable_files.len();
    match prof.feasibility {
        FeasibilityLevel::DirectTranslatable => {
            if let Some(f) = prof.translatable_files.first() {
                (
                    format!("{n} file {} · dịch ngay bằng AI", f.format.label()),
                    VerdictTone::Normal,
                )
            } else {
                (
                    format!("{} · dịch file text trực tiếp", prof.engine.short_badge()),
                    VerdictTone::Normal,
                )
            }
        }
        FeasibilityLevel::AutoTranslateReady => {
            let arch = match prof.arch {
                BinaryArch::X64 => " x64",
                BinaryArch::X86 => " x86",
                BinaryArch::Unknown => "",
            };
            (
                format!("{}{arch} · cài Auto-VH 1-click", prof.engine.short_badge()),
                VerdictTone::Normal,
            )
        }
        FeasibilityLevel::ToolRequired => {
            let how = if prof.engine.is_unreal() {
                if prof.pak_encrypted_hint {
                    "Pak mã hóa · cần AES key + FModel"
                } else if prof.has_iostore {
                    "IoStore · giải nén bằng FModel"
                } else {
                    "Pak · giải nén bằng UnrealPak / FModel"
                }
            } else if matches!(prof.engine, GameEngineKind::Godot3 | GameEngineKind::Godot4) {
                if prof.pck_encrypted_hint {
                    "PCK mã hóa · khó giải nén"
                } else {
                    "PCK · giải nén bằng GDRE Tools"
                }
            } else if prof.engine == GameEngineKind::GameMaker {
                "data.win · cần UndertaleModTool"
            } else if prof.engine == GameEngineKind::ReEngine {
                "RE Engine · cần tool .msg chuyên dụng"
            } else {
                "Cần tool giải nén ngoài"
            };
            (how.to_string(), VerdictTone::Normal)
        }
        FeasibilityLevel::ProtectedOrHard => (
            format!(
                "{} · chưa có cách mở text an toàn",
                prof.engine.short_badge()
            ),
            VerdictTone::Normal,
        ),
    }
}

impl GameVaultApp {
    /// Main body of the `Studio Tự dịch` (Tech Lab) sub-tab.
    pub fn render_viethoa_tech_lab_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.data.dark_mode;

        if self.is_scanning_viethoa_tech && self.viethoa_tech_report.is_none() {
            return studio_frame(
                lab_card(cx, dark)
                    .items_center()
                    .py_12()
                    .gap_3()
                    .child(Spinner::new().color(cx.theme().primary))
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child("Đang phân tích Engine, Font, Text & Bảo vệ toàn bộ thư viện..."),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Unity Mono/IL2CPP · Unreal 4/5 · RPG Maker · Ren'Py · Godot · GameMaker · Anti-Cheat"),
                    ),
            );
        }

        let Some(report) = &self.viethoa_tech_report else {
            return studio_frame(
                lab_card(cx, dark)
                    .items_center()
                    .py_10()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(48.))
                            .rounded_2xl()
                            .bg(cx.theme().primary.opacity(0.14))
                            .text_color(cx.theme().primary)
                            .child(Icon::new(IconName::Palette)),
                    )
                    .child(div().text_base().font_bold().child("Studio Tự Việt hóa"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .max_w(px(640.))
                            .child("GameVault nhận diện Engine từng game, đề xuất 1 cách Việt hóa tốt nhất (Auto-Translator 1-Click cho Unity, tự dịch file text bằng AI, hoặc hướng dẫn giải nén) — luôn tự sao lưu bản gốc để khôi phục 1-click."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .pt_1()
                            .child(
                                Button::new("vh-tech-start-scan")
                                    .primary()
                                    .small()
                                    .icon(IconName::Search)
                                    .label(format!(
                                        "Phân tích {} game trên máy",
                                        self.data.games.len()
                                    ))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.scan_library_viethoa_tech(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("vh-tech-standalone-empty")
                                    .outline()
                                    .small()
                                    .icon(IconName::FileText)
                                    .label("Dịch file rời (.locres / JSON / CSV...)")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.pick_and_translate_standalone_file(None, window, cx);
                                    })),
                            ),
                    ),
            );
        };

        // ── Active filters ──
        let hard_active = self.viethoa_show_hard_group
            || matches!(
                self.viethoa_tech_feasibility_filter,
                Some(FeasibilityLevel::ToolRequired | FeasibilityLevel::ProtectedOrHard)
            );
        let active_kpi = if hard_active {
            KpiFilter::Hard
        } else {
            match self.viethoa_tech_feasibility_filter {
                None => KpiFilter::All,
                Some(FeasibilityLevel::DirectTranslatable) => KpiFilter::Direct,
                Some(FeasibilityLevel::AutoTranslateReady) => KpiFilter::Auto,
                Some(_) => KpiFilter::Hard,
            }
        };

        // ── Filter bar: 2 compact rows ──
        let filter_bar = lab_card(cx, dark)
            .gap_2p5()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(self.vhs_kpi_pill(
                                "vh-kpi-all",
                                "Tất cả",
                                report.scanned_games,
                                cx.theme().primary,
                                KpiFilter::All,
                                active_kpi,
                                cx,
                            ))
                            .child(self.vhs_kpi_pill(
                                "vh-kpi-direct",
                                "Tự dịch ngay",
                                report.direct_count,
                                cx.theme().success,
                                KpiFilter::Direct,
                                active_kpi,
                                cx,
                            ))
                            .child(self.vhs_kpi_pill(
                                "vh-kpi-auto",
                                "Unity Auto-VH",
                                report.auto_translate_count,
                                cx.theme().info,
                                KpiFilter::Auto,
                                active_kpi,
                                cx,
                            ))
                            .child(self.vhs_kpi_pill(
                                "vh-kpi-hard",
                                "Cần tool / Bảo vệ",
                                report.tool_required_count + report.protected_count,
                                cx.theme().warning,
                                KpiFilter::Hard,
                                active_kpi,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new("vh-tech-standalone-top")
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::FileText)
                                    .label("Dịch file rời (.locres / JSON / CSV...)")
                                    .tooltip("Chọn file đã giải nén bằng FModel / GDRE / UndertaleModTool để dịch thẳng bằng AI")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.pick_and_translate_standalone_file(None, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("vh-tech-rescan")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::RefreshCw)
                                    .loading(self.is_scanning_viethoa_tech)
                                    .label("Quét lại")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.scan_library_viethoa_tech(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .w(px(300.))
                            .px_2p5()
                            .py_1()
                            .rounded_lg()
                            .bg(cx.theme().secondary.opacity(0.85))
                            .child(
                                Icon::new(IconName::Search)
                                    .xsmall()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.viethoa_tech_search_input)
                                        .appearance(false)
                                        .bordered(false)
                                        .cleanable(true),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_0p5()
                            .p_0p5()
                            .rounded_lg()
                            .bg(cx.theme().secondary.opacity(0.65))
                            .child(self.vhs_engine_chip("vh-eng-all", "Mọi Engine", None, cx))
                            .child(self.vhs_engine_chip(
                                "vh-eng-unity",
                                "Unity",
                                Some(GameEngineKind::UnityMono),
                                cx,
                            ))
                            .child(self.vhs_engine_chip(
                                "vh-eng-unreal",
                                "Unreal",
                                Some(GameEngineKind::Unreal5),
                                cx,
                            ))
                            .child(self.vhs_engine_chip(
                                "vh-eng-rpgm",
                                "RPG Maker",
                                Some(GameEngineKind::RpgMakerMv),
                                cx,
                            ))
                            .child(self.vhs_engine_chip(
                                "vh-eng-renpy",
                                "Ren'Py",
                                Some(GameEngineKind::RenPy),
                                cx,
                            ))
                            .child(self.vhs_engine_chip(
                                "vh-eng-godot",
                                "Godot",
                                Some(GameEngineKind::Godot4),
                                cx,
                            )),
                    ),
            );

        // ── Filtered + sorted game list ──
        let q = self.viethoa_tech_search_query.trim().to_lowercase();
        let mut filtered: Vec<&GameTechProfile> = report
            .profiles
            .iter()
            .filter(|p| match active_kpi {
                KpiFilter::All => true,
                KpiFilter::Direct => p.feasibility == FeasibilityLevel::DirectTranslatable,
                KpiFilter::Auto => p.feasibility == FeasibilityLevel::AutoTranslateReady,
                KpiFilter::Hard => matches!(
                    p.feasibility,
                    FeasibilityLevel::ToolRequired | FeasibilityLevel::ProtectedOrHard
                ),
            })
            .filter(|p| {
                self.viethoa_tech_engine_filter
                    .is_none_or(|e| engine_filter_matches(e, p.engine))
            })
            .filter(|p| {
                q.is_empty()
                    || p.game_name.to_lowercase().contains(&q)
                    || p.engine.label().to_lowercase().contains(&q)
            })
            .collect();
        filtered.sort_by_key(|p| (p.feasibility, p.game_name.to_lowercase()));

        let selected_profile: Option<&GameTechProfile> = self
            .viethoa_tech_selected_game_id
            .as_deref()
            .and_then(|gid| {
                self.viethoa_tech_cache
                    .get(gid)
                    .or_else(|| report.profiles.iter().find(|p| p.game_id == gid))
            })
            .or_else(|| filtered.first().copied());

        let game_by_id: HashMap<&str, &GameEntry> =
            self.data.games.iter().map(|g| (g.id.as_str(), g)).collect();

        // ── Left: game list with real cover thumbnails ──
        let left_list = lab_card(cx, dark)
            .w(px(350.))
            .flex_shrink_0()
            .gap_2()
            .p_3()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_1()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "{} / {} game",
                                filtered.len(),
                                report.scanned_games
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Dễ làm nhất ở trên"),
                    ),
            )
            .child(if filtered.is_empty() {
                div()
                    .py_6()
                    .px_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Không có game nào khớp bộ lọc hiện tại.")
                    .into_any_element()
            } else {
                div()
                    .id("vh-tech-list-scroll")
                    .flex()
                    .flex_col()
                    .gap_1()
                    .max_h(px(760.))
                    .overflow_y_scroll()
                    .children(filtered.iter().enumerate().map(|(idx, prof)| {
                        let is_sel = selected_profile
                            .map(|sp| sp.game_id == prof.game_id)
                            .unwrap_or(false);
                        let fcol = feasibility_color(prof.feasibility, cx);
                        let gid = prof.game_id.clone();
                        let has_managed =
                            self.viethoa_managed_patch_game_ids.contains(&prof.game_id);
                        let has_xunity = prof.mod_loaders.has_xunity_autotranslator;
                        let (verdict, tone) = verdict_line(prof, has_managed);
                        let verdict_col = match tone {
                            VerdictTone::Good => cx.theme().success,
                            VerdictTone::Danger => cx.theme().danger,
                            VerdictTone::Normal => cx.theme().muted_foreground,
                        };
                        let thumb = game_by_id.get(prof.game_id.as_str()).copied();

                        div()
                            .id(SharedString::from(format!("vh-tech-row-{idx}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2p5()
                            .px_2()
                            .py_1p5()
                            .rounded_lg()
                            .cursor_pointer()
                            .bg(if is_sel {
                                cx.theme().primary.opacity(0.12)
                            } else {
                                cx.theme().secondary.opacity(0.0)
                            })
                            .border_1()
                            .border_color(if is_sel {
                                cx.theme().primary.opacity(0.5)
                            } else {
                                card_hairline_border(dark).opacity(0.0)
                            })
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.viethoa_tech_selected_game_id.as_deref()
                                    != Some(gid.as_str())
                                {
                                    this.viethoa_studio_step = 1;
                                }
                                this.select_viethoa_tech_game(gid.clone(), cx);
                            }))
                            .child(match thumb {
                                Some(g) => render_game_mini_banner(g, 56.0, 32.0, cx),
                                None => div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(56.))
                                    .h(px(32.))
                                    .flex_shrink_0()
                                    .rounded_md()
                                    .bg(cx.theme().secondary)
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(prof.engine.short_badge())
                                    .into_any_element(),
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .min_w_0()
                                    .flex_1()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1p5()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .truncate()
                                                    .flex_1()
                                                    .child(prof.game_name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(prof.engine.short_badge()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1p5()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .size(px(6.))
                                                    .flex_shrink_0()
                                                    .rounded_full()
                                                    .bg(fcol),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .truncate()
                                                    .text_color(verdict_col)
                                                    .child(verdict),
                                            ),
                                    ),
                            )
                            .when(has_managed || has_xunity, |r| {
                                r.child(
                                    div()
                                        .flex_shrink_0()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(cx.theme().success.opacity(0.18))
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().success)
                                        .child(if has_managed {
                                            "Patch ✓"
                                        } else {
                                            "XUnity ✓"
                                        }),
                                )
                            })
                    }))
                    .into_any_element()
            });

        let right_detail: AnyElement = if let Some(prof) = selected_profile {
            self.vhs_render_studio_detail(prof, cx)
        } else {
            lab_card(cx, dark)
                .flex_1()
                .items_center()
                .py_12()
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Chọn một game bên trái để mở Studio Việt hóa cho game đó."),
                )
                .into_any_element()
        };

        studio_frame(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .w_full()
                .child(filter_bar)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap_3()
                        .w_full()
                        .child(left_list)
                        .child(div().flex_1().min_w_0().child(right_detail)),
                ),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn vhs_kpi_pill(
        &self,
        id: &'static str,
        label: &'static str,
        count: usize,
        accent: Hsla,
        kind: KpiFilter,
        active_kind: KpiFilter,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = kind == active_kind;
        div()
            .id(id)
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .px_2p5()
            .py_1()
            .rounded_full()
            .cursor_pointer()
            .bg(if active {
                accent.opacity(0.18)
            } else {
                cx.theme().secondary.opacity(0.7)
            })
            .border_1()
            .border_color(if active {
                accent.opacity(0.55)
            } else {
                card_hairline_border(self.data.dark_mode)
            })
            .hover(|s| s.bg(accent.opacity(0.14)))
            .on_click(cx.listener(move |this, _, _, cx| {
                match kind {
                    KpiFilter::All => {
                        this.viethoa_tech_feasibility_filter = None;
                        this.viethoa_show_hard_group = false;
                    }
                    KpiFilter::Direct => {
                        this.viethoa_tech_feasibility_filter =
                            Some(FeasibilityLevel::DirectTranslatable);
                        this.viethoa_show_hard_group = false;
                    }
                    KpiFilter::Auto => {
                        this.viethoa_tech_feasibility_filter =
                            Some(FeasibilityLevel::AutoTranslateReady);
                        this.viethoa_show_hard_group = false;
                    }
                    KpiFilter::Hard => {
                        this.viethoa_tech_feasibility_filter = None;
                        this.viethoa_show_hard_group = true;
                    }
                }
                cx.notify();
            }))
            .child(
                div()
                    .text_xs()
                    .font_bold()
                    .text_color(if active {
                        accent
                    } else {
                        cx.theme().foreground
                    })
                    .child(count.to_string()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(if active {
                        accent
                    } else {
                        cx.theme().muted_foreground
                    })
                    .child(label),
            )
            .into_any_element()
    }

    fn vhs_engine_chip(
        &self,
        id: &'static str,
        label: &'static str,
        eng: Option<GameEngineKind>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = match (self.viethoa_tech_engine_filter, eng) {
            (None, None) => true,
            (Some(cur), Some(e)) => engine_filter_matches(cur, e),
            _ => false,
        };
        div()
            .id(id)
            .px_2p5()
            .py_0p5()
            .rounded_md()
            .cursor_pointer()
            .text_xs()
            .font_medium()
            .bg(if active {
                cx.theme().group_box
            } else {
                cx.theme().secondary.opacity(0.0)
            })
            .text_color(if active {
                cx.theme().foreground
            } else {
                cx.theme().muted_foreground
            })
            .when(active, |d| d.shadow_xs())
            .hover(|s| s.text_color(cx.theme().foreground))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.viethoa_tech_engine_filter = eng;
                cx.notify();
            }))
            .child(label)
            .into_any_element()
    }

    /// Right panel: Studio header + stepper, ONE recommended path, collapsible tech details and
    /// patch manager.
    fn vhs_render_studio_detail(
        &self,
        prof: &GameTechProfile,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = self.data.dark_mode;
        let game_opt = self.data.games.iter().find(|g| g.id == prof.game_id);
        let patches: &[InstalledPatchRecord] = self
            .viethoa_game_patches
            .get(&prof.game_id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let update_warning = game_opt.and_then(|g| patch_update_conflict_warning(g, patches));
        let has_xunity = prof.mod_loaders.has_xunity_autotranslator;
        let selected_count = prof
            .translatable_files
            .iter()
            .filter(|f| self.viethoa_selected_files.contains(&f.path))
            .count();

        // Stepper state: ① Phân tích ✓ → ② Chọn cách → ③ Dịch thử → ④ Chơi thử
        let step = self.viethoa_studio_step;
        let s2 = step >= 2 || selected_count > 0 || has_xunity || !patches.is_empty();
        let s3 = step >= 3 || has_xunity || !patches.is_empty();
        let s4 = step >= 4;
        let steps: [(&'static str, bool); 4] = [
            ("Phân tích", true),
            ("Chọn cách", s2),
            ("Dịch thử", s3),
            ("Chơi thử", s4),
        ];
        let current_idx = steps.iter().position(|(_, done)| !*done).unwrap_or(4);

        let gid_rescan = prof.game_id.clone();
        let gid_search = prof.game_id.clone();
        let gid_play = prof.game_id.clone();
        let folder_open = prof.game_path.to_string_lossy().to_string();

        // ── 1. Studio header ──
        let header = lab_card(cx, dark)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(match game_opt {
                        Some(g) => render_game_mini_banner(g, 96.0, 54.0, cx),
                        None => div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(96.))
                            .h(px(54.))
                            .flex_shrink_0()
                            .rounded_lg()
                            .bg(cx.theme().secondary)
                            .child(
                                Icon::new(IconName::Palette)
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .into_any_element(),
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .text_base()
                                    .font_bold()
                                    .truncate()
                                    .child(prof.game_name.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(cx.theme().primary.opacity(0.14))
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().primary)
                                            .child(match &prof.engine_version {
                                                Some(v) => format!("{} • {v}", prof.engine.label()),
                                                None => prof.engine.label().to_string(),
                                            }),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(cx.theme().secondary)
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(prof.arch.label()),
                                    )
                                    .when(prof.has_vietnamese_builtin, |r| {
                                        r.child(
                                            div()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_md()
                                                .bg(cx.theme().success.opacity(0.16))
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(cx.theme().success)
                                                .child("Có sẵn Tiếng Việt"),
                                        )
                                    })
                                    .when(update_warning.is_some(), |r| {
                                        r.child(
                                            div()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_md()
                                                .bg(cx.theme().danger.opacity(0.14))
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(cx.theme().danger)
                                                .child("Game vừa có bản cập nhật"),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .when(s3, |r| {
                                r.child(
                                    Button::new("vh-detail-play")
                                        .outline()
                                        .small()
                                        .icon(IconName::Play)
                                        .label("Chơi thử")
                                        .tooltip("Mở game để kiểm tra bản dịch")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.viethoa_studio_step = 4;
                                            this.launch_game(gid_play.clone(), window, cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new("vh-detail-find-5")
                                    .ghost()
                                    .small()
                                    .icon(IconName::Search)
                                    .tooltip("Tìm bản Việt hóa cộng đồng trên 5 kho VN")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_viethoa_for_game(gid_search.clone(), window, cx);
                                    })),
                            )
                            .child(
                                Button::new("vh-detail-open-dir")
                                    .ghost()
                                    .small()
                                    .icon(IconName::FolderOpen)
                                    .tooltip("Mở thư mục game")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_target(&folder_open, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("vh-detail-rescan-one")
                                    .ghost()
                                    .small()
                                    .icon(IconName::RefreshCw)
                                    .tooltip("Phân tích lại game này")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.analyze_single_game_tech(
                                            gid_rescan.clone(),
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            // Stepper
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_2()
                    .rounded_lg()
                    .bg(cx.theme().secondary.opacity(0.45))
                    .children(steps.iter().enumerate().map(|(i, (label, done))| {
                        let is_current = i == current_idx;
                        let (circle_bg, circle_fg, text_col) = if *done {
                            (
                                cx.theme().success.opacity(0.18),
                                cx.theme().success,
                                cx.theme().foreground,
                            )
                        } else if is_current {
                            (
                                cx.theme().primary,
                                cx.theme().primary_foreground,
                                cx.theme().primary,
                            )
                        } else {
                            (
                                cx.theme().secondary,
                                cx.theme().muted_foreground,
                                cx.theme().muted_foreground,
                            )
                        };
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .when(i > 0, |r| {
                                r.child(
                                    Icon::new(IconName::ChevronRight)
                                        .xsmall()
                                        .text_color(cx.theme().muted_foreground.opacity(0.6)),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(20.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(circle_bg)
                                    .text_xs()
                                    .font_bold()
                                    .text_color(circle_fg)
                                    .child(if *done {
                                        Icon::new(IconName::Check).xsmall().into_any_element()
                                    } else {
                                        div().child((i + 1).to_string()).into_any_element()
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .when(is_current || *done, |d| d.font_semibold())
                                    .text_color(text_col)
                                    .child(*label),
                            )
                    })),
            );

        // ── 2. ONE recommended path ──
        let has_text = !prof.translatable_files.is_empty()
            || prof.engine.is_rpg_maker_json()
            || prof.engine == GameEngineKind::RenPy;
        let protected = !prof.protections.is_empty();
        let unity_ok = prof.engine.is_unity()
            && !protected
            && (prof.can_install_unity_autotranslator
                || has_xunity
                || prof.feasibility == FeasibilityLevel::AutoTranslateReady);

        let (hero, secondary): (AnyElement, Option<AnyElement>) = if protected {
            (
                self.vhs_protected_card(prof, has_text, cx),
                if has_text {
                    Some(self.vhs_direct_translator_card(prof, false, cx))
                } else {
                    None
                },
            )
        } else if unity_ok {
            (
                self.vhs_unity_card(prof, cx),
                if !prof.translatable_files.is_empty() {
                    Some(self.vhs_direct_translator_card(prof, false, cx))
                } else {
                    None
                },
            )
        } else if has_text {
            (self.vhs_direct_translator_card(prof, true, cx), None)
        } else if prof.feasibility == FeasibilityLevel::ToolRequired {
            (self.vhs_tool_card(prof, cx), None)
        } else {
            (self.vhs_hard_card(prof, cx), None)
        };

        // ── 3. Collapsible technical details ──
        let details = self.vhs_tech_details_card(prof, cx);

        // ── 4. Patch manager & 1-click rollback ──
        let patch_card = self.vhs_patch_manager_card(prof, patches, update_warning, cx);

        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .child(header)
            .child(hero)
            .when_some(secondary, |c, card| c.child(card))
            .child(details)
            .child(patch_card)
            .into_any_element()
    }

    fn vhs_recommend_badge(&self, accent: Hsla, text: &'static str) -> gpui_kit::Div {
        div()
            .flex_shrink_0()
            .px_2()
            .py_0p5()
            .rounded_full()
            .bg(accent.opacity(0.16))
            .text_xs()
            .font_bold()
            .text_color(accent)
            .child(text)
    }

    fn vhs_unity_card(&self, prof: &GameTechProfile, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.data.dark_mode;
        let ep = self.unity_auto_endpoint;
        let has_xunity = prof.mod_loaders.has_xunity_autotranslator;
        let bridge_running = self
            .ai_bridge_handle
            .as_ref()
            .map(|h| h.stats().running)
            .unwrap_or(false);
        let provider = self.data.viethoa_ai_config.provider;
        let gid_install = prof.game_id.clone();
        let gid_reinstall = prof.game_id.clone();
        let gid_cfg = prof.game_id.clone();
        let cfg_path_open = prof
            .mod_loaders
            .xunity_config_path
            .as_ref()
            .map(|p| p.to_string_lossy().to_string());
        let accent = cx.theme().info;

        let option_tile = |id: &'static str,
                           selected: bool,
                           title: String,
                           desc: String,
                           target: UnityAutoEndpoint| {
            div()
                .id(id)
                .flex()
                .flex_row()
                .items_start()
                .gap_2()
                .flex_1()
                .min_w(px(240.))
                .p_2p5()
                .rounded_lg()
                .cursor_pointer()
                .bg(if selected {
                    cx.theme().primary.opacity(0.10)
                } else {
                    cx.theme().secondary.opacity(0.45)
                })
                .border_1()
                .border_color(if selected {
                    cx.theme().primary.opacity(0.5)
                } else {
                    card_hairline_border(dark)
                })
                .hover(|s| s.bg(cx.theme().list_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.unity_auto_endpoint = target;
                    this.viethoa_studio_step = this.viethoa_studio_step.max(2);
                    cx.notify();
                }))
                .child(
                    div()
                        .mt_0p5()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(16.))
                        .flex_shrink_0()
                        .rounded_full()
                        .border_2()
                        .border_color(if selected {
                            cx.theme().primary
                        } else {
                            cx.theme().muted_foreground.opacity(0.5)
                        })
                        .when(selected, |d| {
                            d.child(div().size(px(8.)).rounded_full().bg(cx.theme().primary))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .min_w_0()
                        .child(div().text_xs().font_semibold().child(title))
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(desc),
                        ),
                )
        };

        let tile_bridge = option_tile(
            "vh-uni-ep-bridge",
            ep == UnityAutoEndpoint::GameVaultAiBridge,
            "GameVault AI Bridge (khuyên dùng)".to_string(),
            format!(
                "Bridge sẽ tự dùng tài khoản AI bạn đang chọn: {}. Cần mở GameVault khi chơi.",
                provider.label()
            ),
            UnityAutoEndpoint::GameVaultAiBridge,
        );
        let tile_google = option_tile(
            "vh-uni-ep-google",
            ep == UnityAutoEndpoint::GoogleTranslateV2,
            "Google Translate".to_string(),
            "Chạy độc lập, miễn phí, không cần GameVault — chất lượng cơ bản.".to_string(),
            UnityAutoEndpoint::GoogleTranslateV2,
        );

        lab_card(cx, dark)
            .border_color(accent.opacity(0.45))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(self.vhs_recommend_badge(accent, "ĐỀ XUẤT TỐT NHẤT"))
                            .child(Icon::new(IconName::Replace).small().text_color(accent))
                            .child(
                                div()
                                    .text_sm()
                                    .font_bold()
                                    .child("Cài Auto-Translator 1-Click"),
                            ),
                    )
                    .when(has_xunity, |r| {
                        r.child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(cx.theme().success.opacity(0.16))
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().success)
                                .child("Đã cài trong game ✓"),
                        )
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!(
                        "Tự chọn đúng BepInEx bản {} · {} + XUnity.AutoTranslator, đặt ngôn ngữ đích Tiếng Việt, font Segoe UI và lưu snapshot để gỡ sạch 1-click. Vào game là chữ tự dịch theo thời gian thực.",
                        prof.engine.label(),
                        prof.arch.label()
                    )),
            )
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground)
                    .child("Nguồn dịch khi chơi:"),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(tile_bridge)
                    .child(tile_google),
            )
            .when(
                ep == UnityAutoEndpoint::GameVaultAiBridge && !bridge_running,
                |card| {
                    card.child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_3()
                            .py_1p5()
                            .rounded_lg()
                            .bg(cx.theme().warning.opacity(0.12))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().warning)
                                    .child("Local AI Bridge đang tắt — bật trước khi vào game để dùng tài khoản AI của bạn."),
                            )
                            .child(
                                Button::new("vh-uni-start-bridge")
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::Play)
                                    .label("Bật Bridge")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_viethoa_ai_bridge(window, cx);
                                    })),
                            ),
                    )
                },
            )
            .when_some(self.unity_auto_status.clone(), |card, msg| {
                card.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().info)
                        .child(msg),
                )
            })
            .when(!prof.can_install_unity_autotranslator && !has_xunity, |card| {
                card.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().warning)
                        .child("Chưa xác định chắc bản Unity / kiến trúc để cài tự động — xem Chi tiết kỹ thuật bên dưới."),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when(!has_xunity, |r| {
                        r.child(
                            Button::new("vh-uni-install-btn")
                                .primary()
                                .small()
                                .icon(IconName::Plus)
                                .loading(self.is_installing_unity_auto)
                                .disabled(!prof.can_install_unity_autotranslator)
                                .label("Cài Auto-Translator 1-Click")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.viethoa_studio_step = this.viethoa_studio_step.max(3);
                                    this.install_unity_autotranslator_for_game(
                                        gid_install.clone(),
                                        window,
                                        cx,
                                    );
                                })),
                        )
                    })
                    .when(has_xunity, |r| {
                        r.child(
                            Button::new("vh-uni-update-cfg")
                                .primary()
                                .small()
                                .icon(IconName::Settings)
                                .label("Cập nhật nguồn dịch")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.update_unity_autotranslator_config_for_game(
                                        gid_cfg.clone(),
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new("vh-uni-reinstall-btn")
                                .outline()
                                .small()
                                .icon(IconName::RotateCw)
                                .loading(self.is_installing_unity_auto)
                                .disabled(!prof.can_install_unity_autotranslator)
                                .label("Cài lại")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.install_unity_autotranslator_for_game(
                                        gid_reinstall.clone(),
                                        window,
                                        cx,
                                    );
                                })),
                        )
                    })
                    .when_some(cfg_path_open, |r, p| {
                        r.child(
                            Button::new("vh-uni-open-ini")
                                .ghost()
                                .small()
                                .icon(IconName::FileText)
                                .label("Mở config .ini")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_target(&p, window, cx);
                                })),
                        )
                    }),
            )
            .into_any_element()
    }

    fn vhs_direct_translator_card(
        &self,
        prof: &GameTechProfile,
        as_hero: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = self.data.dark_mode;
        let cfg = &self.data.viethoa_ai_config;
        let provider = cfg.provider;
        let active_tone = cfg.tone;
        let gid_tr_sample = prof.game_id.clone();
        let gid_tr_full = prof.game_id.clone();
        let gid_font = prof.game_id.clone();
        let gid_web = prof.game_id.clone();
        let can_font_fix = prof.engine.is_rpg_maker_json() || prof.engine == GameEngineKind::RenPy;
        let show_glossary = !self.viethoa_ai_drawer_open;
        let accent = cx.theme().success;

        let selected_count = prof
            .translatable_files
            .iter()
            .filter(|f| self.viethoa_selected_files.contains(&f.path))
            .count();
        let all_paths: Vec<std::path::PathBuf> = prof
            .translatable_files
            .iter()
            .map(|f| f.path.clone())
            .collect();

        let safety_chip = |text: &'static str| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(cx.theme().success.opacity(0.10))
                .text_xs()
                .font_medium()
                .text_color(cx.theme().success)
                .child(Icon::new(IconName::Check).xsmall())
                .child(text)
        };

        lab_card(cx, dark)
            .when(as_hero, |c| c.border_color(accent.opacity(0.45)))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .when(as_hero, |r| {
                                r.child(self.vhs_recommend_badge(accent, "ĐỀ XUẤT TỐT NHẤT"))
                            })
                            .child(Icon::new(IconName::FileText).small().text_color(accent))
                            .child(
                                div()
                                    .text_sm()
                                    .font_bold()
                                    .child(if as_hero {
                                        format!("Tự dịch trực tiếp bằng {}", provider.short_label())
                                    } else {
                                        format!(
                                            "Phương án phụ: dịch file text bằng {}",
                                            provider.short_label()
                                        )
                                    }),
                            ),
                    )
                    .child(
                        Button::new("vh-tr-change-ai")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Settings2)
                            .label("Đổi động cơ dịch")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.viethoa_ai_drawer_open = true;
                                if this.detected_sub_clis.is_empty() {
                                    this.scan_installed_sub_clis(window, cx);
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(safety_chip("Tự sao lưu bản gốc"))
                    .child(safety_chip("Khôi phục gốc 1-click"))
                    .child(safety_chip("Tự khóa mã lệnh game")),
            )
            // Tone picker (per game, right here)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .w(px(76.))
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child("Văn phong"),
                    )
                    .children(TranslationTone::ALL.into_iter().enumerate().map(|(i, tone)| {
                        let sel = active_tone == tone;
                        div()
                            .id(SharedString::from(format!("vh-studio-tone-{i}")))
                            .px_2p5()
                            .py_0p5()
                            .rounded_full()
                            .cursor_pointer()
                            .text_xs()
                            .font_medium()
                            .bg(if sel {
                                cx.theme().primary.opacity(0.16)
                            } else {
                                cx.theme().secondary.opacity(0.7)
                            })
                            .border_1()
                            .border_color(if sel {
                                cx.theme().primary.opacity(0.5)
                            } else {
                                card_hairline_border(dark)
                            })
                            .text_color(if sel {
                                cx.theme().primary
                            } else {
                                cx.theme().muted_foreground
                            })
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.data.viethoa_ai_config.tone = tone;
                                this.viethoa_studio_step = this.viethoa_studio_step.max(2);
                                this.sync_ai_bridge_config();
                                this.persist();
                                cx.notify();
                            }))
                            .child(tone_short_label(tone))
                    })),
            )
            .when(show_glossary, |card| {
                card.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .w(px(76.))
                                .flex_shrink_0()
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().muted_foreground)
                                .child("Glossary"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px_2p5()
                                .py_0p5()
                                .rounded_lg()
                                .bg(cx.theme().secondary.opacity(0.8))
                                .child(
                                    Input::new(&self.ai_glossary_input)
                                        .appearance(false)
                                        .bordered(false)
                                        .cleanable(true),
                                ),
                        )
                        .child(
                            Button::new("vh-studio-glossary-save")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Check)
                                .tooltip("Lưu từ điển tên riêng / thuật ngữ giữ cố định (VD: Geralt; Witcher = Thợ săn quái vật)")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_viethoa_ai_config(window, cx);
                                })),
                        ),
                )
            })
            // File list: bold file name + muted folder
            .when(!prof.translatable_files.is_empty(), |card| {
                card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!(
                                            "Đã chọn {selected_count} / {} file văn bản",
                                            prof.translatable_files.len()
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            Button::new("vh-sel-all-files")
                                                .ghost()
                                                .xsmall()
                                                .label("Chọn tất cả")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    for p in &all_paths {
                                                        this.viethoa_selected_files.insert(p.clone());
                                                    }
                                                    this.viethoa_studio_step =
                                                        this.viethoa_studio_step.max(2);
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            Button::new("vh-clear-all-files")
                                                .ghost()
                                                .xsmall()
                                                .label("Bỏ chọn")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.viethoa_selected_files.clear();
                                                    cx.notify();
                                                })),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id("vh-file-pick-scroll")
                                .flex()
                                .flex_col()
                                .gap_1()
                                .max_h(px(200.))
                                .overflow_y_scroll()
                                .children(prof.translatable_files.iter().take(60).enumerate().map(
                                    |(i, f)| {
                                        let checked = self.viethoa_selected_files.contains(&f.path);
                                        let p_toggle = f.path.clone();
                                        let (fname, fdir) = split_rel_path(&f.rel_path);
                                        div()
                                            .id(SharedString::from(format!("vh-file-pick-{i}")))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .px_2p5()
                                            .py_1()
                                            .rounded_lg()
                                            .cursor_pointer()
                                            .bg(if checked {
                                                cx.theme().success.opacity(0.10)
                                            } else {
                                                cx.theme().secondary.opacity(0.4)
                                            })
                                            .hover(|s| s.bg(cx.theme().list_hover))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if !this.viethoa_selected_files.remove(&p_toggle) {
                                                    this.viethoa_selected_files
                                                        .insert(p_toggle.clone());
                                                }
                                                this.viethoa_studio_step =
                                                    this.viethoa_studio_step.max(2);
                                                cx.notify();
                                            }))
                                            .child(
                                                Icon::new(if checked {
                                                    IconName::CircleCheck
                                                } else {
                                                    IconName::File
                                                })
                                                .xsmall()
                                                .text_color(if checked {
                                                    cx.theme().success
                                                } else {
                                                    cx.theme().muted_foreground
                                                }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .text_xs()
                                                            .font_semibold()
                                                            .child(truncate_chars(&fname, 40)),
                                                    )
                                                    .when(!fdir.is_empty(), |r| {
                                                        r.child(
                                                            div()
                                                                .text_xs()
                                                                .truncate()
                                                                .text_color(
                                                                    cx.theme()
                                                                        .muted_foreground
                                                                        .opacity(0.75),
                                                                )
                                                                .child(fdir),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_md()
                                                    .bg(cx.theme().secondary)
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(f.format.label()),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .w(px(56.))
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(format_short_size(f.size_bytes)),
                                            )
                                    },
                                )),
                        ),
                )
            })
            .when(prof.translatable_files.is_empty(), |card| {
                card.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().warning)
                        .child("Chưa tìm thấy file text mở trong thư mục game (có thể bị đóng gói/mã hóa). Thử \"Dịch file rời\" sau khi giải nén."),
                )
            })
            // Progress bar while translating
            .when_some(self.translation_progress.clone(), |card, (done, total, msg)| {
                let pct = if total > 0 {
                    (done as f32 / total as f32) * 100.0
                } else {
                    0.0
                };
                card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_2p5()
                        .rounded_lg()
                        .bg(cx.theme().primary.opacity(0.08))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(div().text_xs().font_medium().child(msg))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().primary)
                                        .child(format!("{pct:.0}%")),
                                ),
                        )
                        .child(Progress::new("vh-tr-progress").value(pct)),
                )
            })
            // Actions: ONE primary = "Dịch thử 20 câu đầu"
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("vh-tr-run-sample")
                            .when(as_hero, |b| b.primary())
                            .when(!as_hero, |b| b.outline())
                            .small()
                            .icon(IconName::Play)
                            .loading(self.is_translating_files)
                            .disabled(selected_count == 0)
                            .label("Dịch thử 20 câu đầu")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.viethoa_studio_step = this.viethoa_studio_step.max(3);
                                this.run_direct_translation_for_game(
                                    gid_tr_sample.clone(),
                                    Some(20),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new("vh-tr-run-full")
                            .outline()
                            .small()
                            .icon(IconName::Replace)
                            .loading(self.is_translating_files)
                            .disabled(selected_count == 0)
                            .label(format!("Dịch {selected_count} file đã chọn"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.viethoa_studio_step = this.viethoa_studio_step.max(3);
                                this.run_direct_translation_for_game(
                                    gid_tr_full.clone(),
                                    None,
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new("vh-tr-web-pack")
                            .ghost()
                            .small()
                            .icon(IconName::Copy)
                            .disabled(selected_count == 0)
                            .label("Prompt Web Chat")
                            .tooltip("Xuất gói JSON để dán vào web ChatGPT / Claude / Gemini rồi dán kết quả ngược lại")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.generate_web_prompt_for_selected_file(
                                    gid_web.clone(),
                                    0,
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .when(can_font_fix, |r| {
                        r.child(
                            Button::new("vh-tr-font-fix")
                                .ghost()
                                .small()
                                .icon(IconName::Check)
                                .label("Vá Font Tiếng Việt")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.apply_font_fix_for_game(gid_font.clone(), window, cx);
                                })),
                        )
                    }),
            )
            // Web Chat Prompt Pack Session UI (if active)
            .when_some(self.web_prompt_session.as_ref(), |card, sess| {
                let prompt_copy = sess.prompt_text.clone();
                let next_start = sess.start_idx + sess.batch_len;
                let has_next = next_start < sess.total_entries;
                let gid_next = prof.game_id.clone();
                card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p_3()
                        .rounded_xl()
                        .bg(cx.theme().primary.opacity(0.06))
                        .border_1()
                        .border_color(cx.theme().primary.opacity(0.3))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_bold()
                                        .text_color(cx.theme().primary)
                                        .child(format!(
                                            "Gói Web Chat: câu {}–{} / {} ({})",
                                            sess.start_idx + 1,
                                            sess.start_idx + sess.batch_len,
                                            sess.total_entries,
                                            sess.target_file
                                                .file_name()
                                                .and_then(|n| n.to_str())
                                                .unwrap_or("file")
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            Button::new("vh-web-copy-prompt")
                                                .outline()
                                                .xsmall()
                                                .icon(IconName::Copy)
                                                .label("1. Copy Prompt")
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.copy_text(
                                                        &prompt_copy,
                                                        "Prompt JSON dịch game",
                                                        window,
                                                        cx,
                                                    );
                                                })),
                                        )
                                        .when(has_next, |r| {
                                            r.child(
                                                Button::new("vh-web-next-batch")
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(IconName::ArrowRight)
                                                    .label("Gói tiếp")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.generate_web_prompt_for_selected_file(
                                                                gid_next.clone(),
                                                                next_start,
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                        })
                                        .child(
                                            Button::new("vh-web-close")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Close)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.web_prompt_session = None;
                                                    cx.notify();
                                                })),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .px_2p5()
                                        .py_1()
                                        .rounded_lg()
                                        .bg(cx.theme().secondary)
                                        .child(
                                            Input::new(&self.web_prompt_response_input)
                                                .appearance(false)
                                                .bordered(false)
                                                .cleanable(true),
                                        ),
                                )
                                .child(
                                    Button::new("vh-web-apply-clip")
                                        .outline()
                                        .xsmall()
                                        .icon(IconName::Check)
                                        .label("2. Dán từ Clipboard")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.apply_web_prompt_from_clipboard_or_input(
                                                true, window, cx,
                                            );
                                        })),
                                )
                                .child(
                                    Button::new("vh-web-apply-input")
                                        .ghost()
                                        .xsmall()
                                        .label("Áp dụng ô nhập")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.apply_web_prompt_from_clipboard_or_input(
                                                false, window, cx,
                                            );
                                        })),
                                ),
                        ),
                )
            })
            // Bilingual 2-column preview (Gốc | Tiếng Việt)
            .when_some(self.last_translation_summary.as_ref(), |card, summary| {
                card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_3()
                        .rounded_lg()
                        .bg(cx.theme().success.opacity(0.05))
                        .border_1()
                        .border_color(cx.theme().success.opacity(0.3))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .pb_1()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1p5()
                                        .min_w_0()
                                        .child(
                                            Icon::new(IconName::CircleCheck)
                                                .xsmall()
                                                .text_color(cx.theme().success),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(cx.theme().success)
                                                .truncate()
                                                .child(format!(
                                                    "Đã dịch {} câu ({} file){}",
                                                    summary.entries_translated,
                                                    summary.files_processed,
                                                    summary
                                                        .output_path_note
                                                        .as_ref()
                                                        .map(|p| format!(" → {p}"))
                                                        .unwrap_or_default()
                                                )),
                                        ),
                                )
                                .child(
                                    Button::new("vh-clear-tr-preview")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Close)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.last_translation_summary = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_3()
                                .px_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Gốc"),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().success)
                                        .child("Tiếng Việt"),
                                ),
                        )
                        .children(summary.sample_pairs.iter().take(8).map(|(o, t)| {
                            div()
                                .flex()
                                .flex_row()
                                .gap_3()
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .bg(cx.theme().secondary.opacity(0.45))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(truncate_chars(o, 180)),
                                )
                                .child(
                                    div()
                                        .w(px(1.))
                                        .flex_shrink_0()
                                        .bg(card_hairline_border(dark)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_xs()
                                        .font_medium()
                                        .child(truncate_chars(t, 180)),
                                )
                        }))
                        .child(
                            div()
                                .pt_1()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Ổn rồi? Bấm \"Dịch file đã chọn\" để dịch toàn bộ, rồi ▶ Chơi thử ở đầu Studio."),
                        ),
                )
            })
            .into_any_element()
    }

    fn vhs_tool_card(&self, prof: &GameTechProfile, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.data.dark_mode;
        let accent = cx.theme().warning;
        let ai_name = self.data.viethoa_ai_config.provider.short_label();
        let folder_open = prof.game_path.to_string_lossy().to_string();
        let tool_names: Vec<String> = prof
            .recommended_tools
            .iter()
            .take(3)
            .map(|t| t.name.clone())
            .collect();

        let step_row = |num: usize, title: String, detail: String| {
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap_2p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(22.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(accent.opacity(0.16))
                        .text_xs()
                        .font_bold()
                        .text_color(accent)
                        .child(num.to_string()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_xs().font_semibold().child(title))
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(detail),
                        ),
                )
        };

        lab_card(cx, dark)
            .border_color(accent.opacity(0.45))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(self.vhs_recommend_badge(accent, "ĐỀ XUẤT"))
                    .child(Icon::new(IconName::FolderOpen).small().text_color(accent))
                    .child(
                        div()
                            .text_sm()
                            .font_bold()
                            .child("Hướng dẫn giải nén & Nạp file vào GameVault"),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(prof.feasibility_reason.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(step_row(
                        1,
                        "Giải nén bằng công cụ chuyên dụng".to_string(),
                        if tool_names.is_empty() {
                            "Xem công cụ đề xuất trong Chi tiết kỹ thuật bên dưới.".to_string()
                        } else {
                            format!("Dùng {} để mở gói dữ liệu của game.", tool_names.join(" / "))
                        },
                    ))
                    .when(!prof.recommended_tools.is_empty(), |c| {
                        c.child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap_1p5()
                                .pl_8()
                                .children(prof.recommended_tools.iter().take(3).enumerate().map(
                                    |(i, t)| {
                                        let url = t.url.clone();
                                        Button::new(SharedString::from(format!("vh-tool-open-{i}")))
                                            .outline()
                                            .xsmall()
                                            .icon(IconName::ExternalLink)
                                            .label(t.name.clone())
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_target(&url, window, cx);
                                            }))
                                    },
                                )),
                        )
                    })
                    .child(step_row(
                        2,
                        "Xuất file văn bản".to_string(),
                        "Tìm file .locres / .json / .csv / .po / .txt chứa hội thoại, copy ra một thư mục riêng.".to_string(),
                    ))
                    .child(step_row(
                        3,
                        format!("Nạp file vào GameVault & dịch bằng {ai_name}"),
                        "GameVault giữ nguyên mã lệnh, tự sao lưu bản gốc.".to_string(),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .pl_8()
                            .child(
                                Button::new("vh-tool-load-sample")
                                    .primary()
                                    .small()
                                    .icon(IconName::Play)
                                    .loading(self.is_translating_files)
                                    .label("Nạp file & Dịch thử 20 câu")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.viethoa_studio_step = this.viethoa_studio_step.max(3);
                                        this.pick_and_translate_standalone_file(Some(20), window, cx);
                                    })),
                            )
                            .child(
                                Button::new("vh-tool-load-full")
                                    .outline()
                                    .small()
                                    .icon(IconName::FileText)
                                    .loading(self.is_translating_files)
                                    .label("Nạp & dịch toàn bộ")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.viethoa_studio_step = this.viethoa_studio_step.max(3);
                                        this.pick_and_translate_standalone_file(None, window, cx);
                                    })),
                            ),
                    )
                    .child(step_row(
                        4,
                        "Đóng gói lại & Cài Patch".to_string(),
                        "Repack bằng tool ở bước 1, rồi bấm \"Cài Patch\" ở khối Quản lý Patch bên dưới để GameVault sao lưu & khôi phục gốc 1-click.".to_string(),
                    )),
            )
            .when_some(self.last_translation_summary.as_ref(), |card, summary| {
                card.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(cx.theme().success.opacity(0.08))
                        .text_xs()
                        .text_color(cx.theme().success)
                        .child(format!(
                            "Đã dịch {} câu ({} file){}",
                            summary.entries_translated,
                            summary.files_processed,
                            summary
                                .output_path_note
                                .as_ref()
                                .map(|p| format!(" → {p}"))
                                .unwrap_or_default()
                        )),
                )
            })
            .child(
                div().child(
                    Button::new("vh-tool-open-dir")
                        .ghost()
                        .xsmall()
                        .icon(IconName::FolderOpen)
                        .label("Mở thư mục game")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_target(&folder_open, window, cx);
                        })),
                ),
            )
            .into_any_element()
    }

    fn vhs_protected_card(
        &self,
        prof: &GameTechProfile,
        has_text: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = self.data.dark_mode;
        let danger = cx.theme().danger;
        let gid_search = prof.game_id.clone();

        lab_card(cx, dark)
            .border_color(danger.opacity(0.5))
            .bg(danger.opacity(0.05))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(Icon::new(IconName::TriangleAlert).small().text_color(danger))
                    .child(
                        div()
                            .text_sm()
                            .font_bold()
                            .text_color(danger)
                            .child("Game có Anti-Cheat — KHÔNG dùng DLL hook / Auto-Translator"),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().foreground)
                    .child(format!(
                        "Phát hiện: {}. Cài BepInEx / XUnity / MelonLoader / UE4SS hoặc sửa file exe có thể khiến tài khoản bị khóa vĩnh viễn.",
                        prof.protections.join(" • ")
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().success)
                            .child("✓ An toàn: dùng bản Việt hóa cộng đồng chính thức (nếu có)."),
                    )
                    .when(has_text, |c| {
                        c.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().success)
                                .child("✓ An toàn: dịch file text mở bên dưới (không can thiệp tiến trình game)."),
                        )
                    }),
            )
            .child(
                div().child(
                    Button::new("vh-protected-search")
                        .outline()
                        .small()
                        .icon(IconName::Search)
                        .label("Tìm bản Việt hóa cộng đồng")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_viethoa_for_game(gid_search.clone(), window, cx);
                        })),
                ),
            )
            .into_any_element()
    }

    fn vhs_hard_card(&self, prof: &GameTechProfile, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.data.dark_mode;
        let warn = cx.theme().warning;
        let gid_search = prof.game_id.clone();

        lab_card(cx, dark)
            .border_color(warn.opacity(0.4))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(Icon::new(IconName::CircleAlert).small().text_color(warn))
                    .child(
                        div()
                            .text_sm()
                            .font_bold()
                            .child("Chưa có cách tự Việt hóa an toàn cho game này"),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(prof.feasibility_reason.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("vh-hard-search")
                            .primary()
                            .small()
                            .icon(IconName::Search)
                            .label("Tìm bản Việt hóa cộng đồng")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_viethoa_for_game(gid_search.clone(), window, cx);
                            })),
                    )
                    .child(
                        Button::new("vh-hard-standalone")
                            .outline()
                            .small()
                            .icon(IconName::FileText)
                            .label("Dịch file đã trích xuất")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.pick_and_translate_standalone_file(Some(20), window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn vhs_tech_details_card(&self, prof: &GameTechProfile, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.data.dark_mode;
        let open = self.viethoa_show_tech_details;
        let fcol = feasibility_color(prof.feasibility, cx);
        let font_col = font_risk_color(prof.font_risk, cx);

        let mut mods = Vec::new();
        if prof.mod_loaders.has_bepinex {
            mods.push("BepInEx");
        }
        if prof.mod_loaders.has_xunity_autotranslator {
            mods.push("XUnity.AutoTranslator");
        }
        if prof.mod_loaders.has_melonloader {
            mods.push("MelonLoader");
        }
        if prof.mod_loaders.has_ue4ss {
            mods.push("UE4SS");
        }
        if prof.mod_loaders.has_unreal_mods_dir {
            mods.push("~mods");
        }
        if prof.mod_loaders.has_reframework {
            mods.push("REFramework");
        }

        lab_card(cx, dark)
            .gap_2p5()
            .py_3()
            .child(
                div()
                    .id("vh-tech-details-toggle")
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.viethoa_show_tech_details = !this.viethoa_show_tech_details;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(
                                Icon::new(if open {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .xsmall()
                                .text_color(cx.theme().muted_foreground),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .child("Chi tiết kỹ thuật & Hướng dẫn chuyên sâu"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("(Font, Bảo vệ, Mod Loader, Playbook)"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(font_col.opacity(0.14))
                                    .text_xs()
                                    .text_color(font_col)
                                    .child(format!("Font: {}", prof.font_risk.label())),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(if prof.protections.is_empty() {
                                        cx.theme().success.opacity(0.12)
                                    } else {
                                        cx.theme().danger.opacity(0.14)
                                    })
                                    .text_xs()
                                    .text_color(if prof.protections.is_empty() {
                                        cx.theme().success
                                    } else {
                                        cx.theme().danger
                                    })
                                    .child(if prof.protections.is_empty() {
                                        "Không Anti-Cheat".to_string()
                                    } else {
                                        format!("{} bảo vệ", prof.protections.len())
                                    }),
                            ),
                    ),
            )
            .when(open, |card| {
                card.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(fcol.opacity(0.08))
                        .border_1()
                        .border_color(fcol.opacity(0.25))
                        .text_xs()
                        .child(format!(
                            "{} — {}",
                            prof.feasibility.label(),
                            prof.feasibility_reason
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(220.))
                                .p_2p5()
                                .rounded_lg()
                                .bg(cx.theme().secondary.opacity(0.55))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .child("Rủi ro Font tiếng Việt"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(font_col)
                                                .child(prof.font_risk.label()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(prof.font_notes.clone()),
                                )
                                .when(prof.has_textmeshpro, |c| {
                                    c.child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().warning)
                                            .child("Dùng TextMeshPro — có thể cần font asset có dấu tiếng Việt."),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(220.))
                                .p_2p5()
                                .rounded_lg()
                                .bg(cx.theme().secondary.opacity(0.55))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_xs().font_semibold().child("Bảo vệ & Mod Loader"))
                                .child(if prof.protections.is_empty() {
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().success)
                                        .child("Không phát hiện Anti-Cheat hay DRM chặn mod")
                                } else {
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().danger)
                                        .child(format!(
                                            "Phát hiện: {}",
                                            prof.protections.join(" • ")
                                        ))
                                })
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(if mods.is_empty() {
                                            "Mod Loader đã cài: Chưa có".to_string()
                                        } else {
                                            format!("Mod Loader đã cài: {}", mods.join(", "))
                                        }),
                                ),
                        ),
                )
                .when(!prof.playbook_steps.is_empty(), |c| {
                    c.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("Playbook cho {}", prof.engine.label())),
                            )
                            .children(prof.playbook_steps.iter().map(|st| {
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_start()
                                    .gap_2p5()
                                    .p_2p5()
                                    .rounded_lg()
                                    .bg(cx.theme().secondary.opacity(0.45))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .size(px(22.))
                                            .flex_shrink_0()
                                            .rounded_full()
                                            .bg(cx.theme().primary.opacity(0.16))
                                            .text_xs()
                                            .font_bold()
                                            .text_color(cx.theme().primary)
                                            .child(st.step_num.to_string()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .child(st.title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(st.detail.clone()),
                                            )
                                            .when_some(st.hint.clone(), |col, hint| {
                                                col.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(cx.theme().info)
                                                        .child(format!("Mẹo: {hint}")),
                                                )
                                            }),
                                    )
                            })),
                    )
                })
                .when(!prof.recommended_tools.is_empty(), |c| {
                    c.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Công cụ chuyên dụng"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .children(prof.recommended_tools.iter().enumerate().map(
                                        |(i, t)| {
                                            let url = t.url.clone();
                                            div()
                                                .id(SharedString::from(format!("vh-tool-link-{i}")))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_1p5()
                                                .px_2p5()
                                                .py_1()
                                                .rounded_lg()
                                                .bg(cx.theme().secondary.opacity(0.7))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(cx.theme().list_hover))
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.open_target(&url, window, cx);
                                                }))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_semibold()
                                                        .child(t.name.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(format!("— {}", t.role)),
                                                )
                                                .child(
                                                    Icon::new(IconName::ExternalLink)
                                                        .xsmall()
                                                        .text_color(cx.theme().muted_foreground),
                                                )
                                        },
                                    )),
                            ),
                    )
                })
            })
            .into_any_element()
    }

    fn vhs_patch_manager_card(
        &self,
        prof: &GameTechProfile,
        patches: &[InstalledPatchRecord],
        update_warning: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = self.data.dark_mode;
        let gid_zip = prof.game_id.clone();
        let gid_dir = prof.game_id.clone();

        lab_card(cx, dark)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::HardDrive)
                                    .small()
                                    .text_color(cx.theme().primary),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_bold()
                                    .child("Quản lý Patch & Khôi phục gốc 1-Click"),
                            )
                            .when(!patches.is_empty(), |r| {
                                r.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(cx.theme().success.opacity(0.14))
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(cx.theme().success)
                                        .child(format!("{} patch", patches.len())),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new("vh-patch-install-file")
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::Plus)
                                    .label("Cài Patch (.zip / .pak)")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.pick_and_install_patch_for_game(
                                            gid_zip.clone(),
                                            false,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("vh-patch-install-dir")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::FolderOpen)
                                    .label("Cài thư mục Patch")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.pick_and_install_patch_for_game(
                                            gid_dir.clone(),
                                            true,
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            .when_some(update_warning, |card, warn| {
                card.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(cx.theme().danger.opacity(0.12))
                        .border_1()
                        .border_color(cx.theme().danger.opacity(0.45))
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .small()
                                .text_color(cx.theme().danger),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(cx.theme().danger)
                                .child(warn),
                        ),
                )
            })
            .child(if patches.is_empty() {
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Chưa có patch nào do GameVault quản lý. Mọi patch / Auto-Translator / bản tự dịch đều được sao lưu file gốc để gỡ sạch 1-click.")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .children(patches.iter().enumerate().map(|(i, rec)| {
                        let gid_rb = rec.game_id.clone();
                        let pid_rb = rec.patch_id.clone();
                        let ts = rec
                            .installed_at
                            .with_timezone(&Local)
                            .format("%d/%m/%Y %H:%M")
                            .to_string();

                        div()
                            .id(SharedString::from(format!("vh-patch-item-{i}")))
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .p_2p5()
                            .rounded_lg()
                            .bg(cx.theme().secondary.opacity(0.5))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .min_w_0()
                                    .flex_1()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .truncate()
                                                    .child(rec.label.clone()),
                                            )
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_md()
                                                    .bg(cx.theme().primary.opacity(0.14))
                                                    .text_xs()
                                                    .text_color(cx.theme().primary)
                                                    .child(rec.kind.label()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!(
                                                "{ts} • {} file mới, {} file gốc đã sao lưu{}",
                                                rec.added_files.len(),
                                                rec.overwritten_files.len(),
                                                rec.game_version_at_install
                                                    .as_ref()
                                                    .map(|v| format!(" • bản {v}"))
                                                    .unwrap_or_default()
                                            )),
                                    ),
                            )
                            .child(
                                Button::new(SharedString::from(format!("vh-patch-rb-{i}")))
                                    .danger()
                                    .xsmall()
                                    .icon(IconName::RotateCw)
                                    .label("Khôi phục gốc")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.rollback_viethoa_patch(
                                            gid_rb.clone(),
                                            pid_rb.clone(),
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                    }))
                    .into_any_element()
            })
            .into_any_element()
    }

    // ── ⚡ Động cơ dịch: slide-over drawer + full AiHub page (shared panel) ──────────────

    /// Slide-over drawer docked to the right of `render_viethoa_view`.
    pub fn render_viethoa_ai_drawer(&self, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.data.dark_mode;
        let panel = self.render_ai_engine_panel(true, cx);

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                div()
                    .id("vh-ai-drawer-scrim")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(cx.theme().background.opacity(0.45))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.viethoa_ai_drawer_open = false;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("vh-ai-drawer")
                    .occlude()
                    .absolute()
                    .top_0()
                    .right_0()
                    .h_full()
                    .w(px(460.))
                    .flex()
                    .flex_col()
                    .bg(cx.theme().background)
                    .border_l_1()
                    .border_color(card_hairline_border(dark))
                    .shadow_lg()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_4()
                            .py_3()
                            .border_b_1()
                            .border_color(card_hairline_border(dark))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .size(px(28.))
                                            .rounded_lg()
                                            .bg(cx.theme().primary.opacity(0.14))
                                            .text_color(cx.theme().primary)
                                            .child(Icon::new(IconName::SquareTerminal).small()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_bold()
                                                    .child("⚡ Động cơ dịch"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(
                                                        "Chọn AI dùng cho Studio & Auto-Translator",
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        Button::new("vh-ai-drawer-full")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::LayoutDashboard)
                                            .tooltip("Mở toàn màn hình")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.viethoa_ai_drawer_open = false;
                                                this.viethoa_sub_tab = VietHoaSubTab::AiHub;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("vh-ai-drawer-close")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Close)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.viethoa_ai_drawer_open = false;
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("vh-ai-drawer-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p_4()
                            .child(panel),
                    ),
            )
            .into_any_element()
    }

    /// Full-page variant (`VietHoaSubTab::AiHub`, e.g. opened directly by `shot_tour`).
    pub fn render_viethoa_ai_hub_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.data.dark_mode;
        let panel = self.render_ai_engine_panel(false, cx);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .max_w(px(920.))
            .mx_auto()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        Button::new("vh-aihub-back")
                            .ghost()
                            .small()
                            .icon(IconName::ArrowLeft)
                            .label("Quay lại Studio Tự dịch")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.viethoa_sub_tab = VietHoaSubTab::TechLab;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("vh-aihub-to-drawer")
                            .ghost()
                            .small()
                            .icon(IconName::Menu)
                            .label("Thu gọn thành panel trượt")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.viethoa_sub_tab = VietHoaSubTab::TechLab;
                                this.viethoa_ai_drawer_open = true;
                                cx.notify();
                            })),
                    ),
            )
            .child(lab_card(cx, dark).p_5().child(panel))
            .into_any_element()
    }

    /// Shared engine picker: ONE honest list sorted by real status
    /// (Subscription on this PC → Free → collapsed Advanced) + compact test bar.
    pub fn render_ai_engine_panel(
        &self,
        compact_drawer: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = self.data.dark_mode;
        let cfg = &self.data.viethoa_ai_config;
        let active_p = cfg.provider;
        let active_is_advanced = ADVANCED_PROVIDERS.contains(&active_p);
        let show_advanced = self.viethoa_show_advanced_ai || active_is_advanced;
        let scanned = !self.detected_sub_clis.is_empty();

        // ── Current engine summary ──
        let summary = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(cx.theme().primary.opacity(0.08))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Đang dùng"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_bold()
                            .truncate()
                            .child(active_p.label()),
                    ),
            )
            .child(
                Button::new("vh-ai-scan-clis")
                    .ghost()
                    .xsmall()
                    .icon(IconName::RefreshCw)
                    .label(if scanned {
                        "Kiểm tra lại"
                    } else {
                        "Kiểm tra máy"
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.scan_installed_sub_clis(window, cx);
                    })),
            );

        // ── Group 1: Subscription accounts on this PC (0đ extra) ──
        let mut sub_rows: Vec<AnyElement> = Vec::new();
        for (i, p) in AiProviderKind::SUBSCRIPTION_CLIS.into_iter().enumerate() {
            let det = self.detected_sub_clis.iter().find(|s| s.provider == p);
            let binary = det.map(|d| d.binary_name).unwrap_or(sub_binary_fallback(p));
            let (status, status_col, action) = match det {
                Some(st) if st.installed => (
                    format!(
                        "Sẵn sàng ✓{}",
                        st.version_text
                            .as_ref()
                            .map(|v| format!(" ({})", truncate_chars(v.trim(), 16)))
                            .unwrap_or_default()
                    ),
                    cx.theme().success,
                    AiRowAction::Login("Đăng nhập"),
                ),
                Some(_) => (
                    "Chưa cài".to_string(),
                    cx.theme().warning.opacity(0.85),
                    AiRowAction::Login("Cài đặt"),
                ),
                None => (
                    "Chưa kiểm tra".to_string(),
                    cx.theme().muted_foreground,
                    AiRowAction::Scan,
                ),
            };
            sub_rows.push(self.vhs_ai_provider_row(
                SharedString::from(format!("vh-ai-sub-{i}")),
                p,
                sub_plan_name(p).to_string(),
                if compact_drawer {
                    format!("qua `{binary}`")
                } else {
                    format!("qua `{binary}` CLI · đăng nhập OAuth chính chủ, không cần API Key")
                },
                status,
                status_col,
                action,
                cx,
            ));
        }
        let group_sub = div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(vhs_section_title(
                "Tài khoản Subscription trên máy",
                "Chi phí 0đ thêm",
                cx.theme().success,
                cx,
            ))
            .children(sub_rows);

        // ── Group 2: Free, no account ──
        let google_row = self.vhs_ai_provider_row(
            SharedString::from("vh-ai-google"),
            AiProviderKind::GoogleFree,
            "Google Translate".to_string(),
            "Nhanh, miễn phí · chất lượng cơ bản".to_string(),
            "Luôn sẵn sàng".to_string(),
            cx.theme().success,
            AiRowAction::None,
            cx,
        );
        let group_free = div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(vhs_section_title(
                "Miễn phí",
                "Không cần tài khoản",
                cx.theme().warning,
                cx,
            ))
            .child(google_row);

        // ── Group 3: Advanced (collapsed by default) ──
        let mut adv_rows: Vec<AnyElement> = Vec::new();
        if show_advanced {
            for (i, p) in ADVANCED_PROVIDERS.into_iter().enumerate() {
                let is_active = p == active_p;
                let (sub, status, status_col) = match p {
                    AiProviderKind::OllamaLocal => {
                        let det = self.detected_sub_clis.iter().find(|s| s.provider == p);
                        let (st, col) = match det {
                            Some(d) if d.installed => ("Đã cài ✓".to_string(), cx.theme().success),
                            Some(_) => ("Chưa cài".to_string(), cx.theme().warning.opacity(0.85)),
                            None => ("Offline".to_string(), cx.theme().muted_foreground),
                        };
                        (
                            "Chạy offline trên máy · cần Ollama + model".to_string(),
                            st,
                            col,
                        )
                    }
                    AiProviderKind::OpenAiCompatible => (
                        "LM Studio, DeepSeek, OpenRouter, Sub Proxy...".to_string(),
                        "Tùy chỉnh".to_string(),
                        cx.theme().muted_foreground,
                    ),
                    _ => {
                        let (st, col) = if is_active && cfg.api_key.trim().is_empty() {
                            ("Thiếu API Key".to_string(), cx.theme().warning)
                        } else if is_active {
                            ("Đã nhập Key".to_string(), cx.theme().success)
                        } else {
                            ("Cần API Key".to_string(), cx.theme().muted_foreground)
                        };
                        ("Trả phí theo lượng dùng".to_string(), st, col)
                    }
                };
                adv_rows.push(self.vhs_ai_provider_row(
                    SharedString::from(format!("vh-ai-adv-{i}")),
                    p,
                    p.label().to_string(),
                    sub,
                    status,
                    status_col,
                    AiRowAction::None,
                    cx,
                ));
            }
        }

        let show_endpoint = matches!(
            active_p,
            AiProviderKind::OllamaLocal
                | AiProviderKind::OpenAiCompatible
                | AiProviderKind::OpenAiApi
                | AiProviderKind::AnthropicApi
        );
        let show_api_key = active_p.needs_api_key() || active_p == AiProviderKind::OpenAiCompatible;
        let show_cli_path = active_p.is_sub_cli();
        let show_model = active_p != AiProviderKind::GoogleFree;

        let group_adv =
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .id("vh-ai-adv-toggle")
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_1()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(cx.theme().list_hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.viethoa_show_advanced_ai = !this.viethoa_show_advanced_ai;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Icon::new(if show_advanced {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .xsmall()
                                    .text_color(cx.theme().muted_foreground),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .child("API Key, Local LLM & Nâng cao"),
                                ),
                        )
                        .when(active_is_advanced, |r| {
                            r.child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(cx.theme().primary.opacity(0.14))
                                    .text_xs()
                                    .text_color(cx.theme().primary)
                                    .child("Đang dùng"),
                            )
                        }),
                )
                .when(show_advanced, |g| {
                    g.children(adv_rows)
                        // Per-provider config fields
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .mt_1()
                                .p_3()
                                .rounded_lg()
                                .bg(cx.theme().secondary.opacity(0.35))
                                .border_1()
                                .border_color(card_hairline_border(dark))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div().text_xs().font_semibold().truncate().child(
                                                format!("Cấu hình: {}", active_p.short_label()),
                                            ),
                                        )
                                        .child(
                                            Button::new("vh-ai-save-cfg")
                                                .outline()
                                                .xsmall()
                                                .icon(IconName::Check)
                                                .label("Lưu cấu hình")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.save_viethoa_ai_config(window, cx);
                                                })),
                                        ),
                                )
                                .when(show_model, |c| {
                                    c.child(self.vhs_labeled_input(
                                        "Model (trống = mặc định của gói)",
                                        &self.ai_model_input,
                                        cx,
                                    ))
                                })
                                .when(show_endpoint, |c| {
                                    c.child(self.vhs_labeled_input(
                                        "Endpoint URL",
                                        &self.ai_endpoint_input,
                                        cx,
                                    ))
                                })
                                .when(show_api_key, |c| {
                                    c.child(self.vhs_api_key_field(active_p, cx))
                                })
                                .when(show_cli_path, |c| {
                                    c.child(self.vhs_labeled_input(
                                        "Đường dẫn CLI (trống = tự tìm trong PATH)",
                                        &self.ai_cli_path_input,
                                        cx,
                                    ))
                                })
                                .child(self.vhs_labeled_input(
                                    "Glossary — tên riêng / thuật ngữ giữ cố định",
                                    &self.ai_glossary_input,
                                    cx,
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("Ngôn ngữ gốc:"),
                                        )
                                        .children(
                                            [
                                                ("en", "Anh"),
                                                ("ja", "Nhật"),
                                                ("zh-CN", "Trung"),
                                                ("ko", "Hàn"),
                                                ("auto", "Tự động"),
                                            ]
                                            .into_iter()
                                            .enumerate()
                                            .map(
                                                |(i, (code, lbl))| {
                                                    let sel =
                                                        cfg.source_lang.eq_ignore_ascii_case(code);
                                                    let code_s = code.to_string();
                                                    Button::new(SharedString::from(format!(
                                                        "vh-lang-{i}"
                                                    )))
                                                    .xsmall()
                                                    .when(sel, |b| b.primary())
                                                    .when(!sel, |b| b.ghost())
                                                    .label(lbl)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.data.viethoa_ai_config.source_lang =
                                                            code_s.clone();
                                                        this.sync_ai_bridge_config();
                                                        this.persist();
                                                        cx.notify();
                                                    }))
                                                },
                                            ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("Số câu / lượt:"),
                                        )
                                        .children([10usize, 20, 35].into_iter().map(|bs| {
                                            let sel = cfg.batch_size == bs;
                                            Button::new(SharedString::from(format!("vh-bs-{bs}")))
                                                .xsmall()
                                                .when(sel, |b| b.primary())
                                                .when(!sel, |b| b.ghost())
                                                .label(format!("{bs}"))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.data.viethoa_ai_config.batch_size = bs;
                                                    this.persist();
                                                    cx.notify();
                                                }))
                                        })),
                                ),
                        )
                        .child(self.vhs_bridge_block(compact_drawer, cx))
                });

        // ── Test bar ──
        let test_bar = div()
            .flex()
            .flex_col()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(card_hairline_border(dark))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_2p5()
                            .py_1()
                            .rounded_lg()
                            .bg(cx.theme().secondary.opacity(0.8))
                            .child(
                                Input::new(&self.ai_test_sample_input)
                                    .appearance(false)
                                    .bordered(false),
                            ),
                    )
                    .child(
                        Button::new("vh-ai-run-test")
                            .primary()
                            .small()
                            .icon(IconName::Play)
                            .loading(self.is_testing_ai)
                            .label("Test thử")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.test_viethoa_ai_provider(window, cx);
                            })),
                    ),
            )
            .when_some(self.ai_test_output.as_ref(), |c, res| {
                let (is_ok, text) = match res {
                    Ok(v) => (true, format!("✓ {v}")),
                    Err(e) => (false, format!("Lỗi: {e}")),
                };
                let col = if is_ok {
                    cx.theme().success
                } else {
                    cx.theme().danger
                };
                c.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(col.opacity(0.10))
                        .border_1()
                        .border_color(col.opacity(0.35))
                        .text_xs()
                        .text_color(col)
                        .child(text),
                )
            });

        div()
            .flex()
            .flex_col()
            .gap_4()
            .w_full()
            .child(summary)
            .child(group_sub)
            .child(group_free)
            .child(group_adv)
            .child(test_bar)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn vhs_ai_provider_row(
        &self,
        id: SharedString,
        p: AiProviderKind,
        name: String,
        sub: String,
        status: String,
        status_col: Hsla,
        action: AiRowAction,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = self.data.dark_mode;
        let sel = self.data.viethoa_ai_config.provider == p;
        let action_id = SharedString::from(format!("{}-act", &*id));

        div()
            .id(id)
            .flex()
            .flex_row()
            .items_center()
            .gap_2p5()
            .px_3()
            .py_2()
            .rounded_lg()
            .cursor_pointer()
            .bg(if sel {
                cx.theme().primary.opacity(0.10)
            } else {
                cx.theme().secondary.opacity(0.4)
            })
            .border_1()
            .border_color(if sel {
                cx.theme().primary.opacity(0.5)
            } else {
                card_hairline_border(dark)
            })
            .hover(|s| s.bg(cx.theme().list_hover))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_viethoa_ai_provider(p, window, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(16.))
                    .flex_shrink_0()
                    .rounded_full()
                    .border_2()
                    .border_color(if sel {
                        cx.theme().primary
                    } else {
                        cx.theme().muted_foreground.opacity(0.5)
                    })
                    .when(sel, |d| {
                        d.child(div().size(px(8.)).rounded_full().bg(cx.theme().primary))
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .min_w_0()
                    .flex_1()
                    .child(div().text_xs().font_semibold().truncate().child(name))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(sub),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .font_medium()
                    .text_color(status_col)
                    .child(status),
            )
            .when(action != AiRowAction::None, |r| {
                r.child(
                    div()
                        .flex_shrink_0()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(match action {
                            AiRowAction::Login(label) => Button::new(action_id)
                                .ghost()
                                .xsmall()
                                .icon(IconName::SquareTerminal)
                                .label(label)
                                .tooltip("Mở PowerShell để cài / đăng nhập tài khoản chính chủ")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.launch_sub_cli_login(p, window, cx);
                                })),
                            _ => Button::new(action_id)
                                .ghost()
                                .xsmall()
                                .icon(IconName::Search)
                                .label("Kiểm tra")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.scan_installed_sub_clis(window, cx);
                                })),
                        }),
                )
            })
            .into_any_element()
    }

    fn vhs_api_key_field(&self, active_p: AiProviderKind, cx: &mut Context<Self>) -> AnyElement {
        let key_empty = self.ai_api_key_input.read(cx).value().trim().is_empty();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child(if active_p == AiProviderKind::OpenAiCompatible {
                                "API Key / Proxy Token (tuỳ chọn)"
                            } else {
                                "API Key"
                            }),
                    )
                    .child(
                        Button::new("vh-toggle-key-vis")
                            .ghost()
                            .xsmall()
                            .icon(if self.ai_show_api_key {
                                IconName::EyeOff
                            } else {
                                IconName::Eye
                            })
                            .label(if self.ai_show_api_key {
                                "Ẩn"
                            } else {
                                "Hiện"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ai_show_api_key = !this.ai_show_api_key;
                                cx.notify();
                            })),
                    ),
            )
            .child(if self.ai_show_api_key || key_empty {
                div()
                    .px_2p5()
                    .py_1()
                    .rounded_lg()
                    .bg(cx.theme().secondary.opacity(0.8))
                    .child(
                        Input::new(&self.ai_api_key_input)
                            .appearance(false)
                            .bordered(false)
                            .cleanable(true),
                    )
                    .into_any_element()
            } else {
                let val = self.ai_api_key_input.read(cx).value().to_string();
                let tail: String = val
                    .chars()
                    .rev()
                    .take(4)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                div()
                    .px_3()
                    .py_1p5()
                    .rounded_lg()
                    .bg(cx.theme().secondary.opacity(0.8))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("••••••••••••••••{tail}  (bấm Hiện để sửa)"))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn vhs_bridge_block(&self, compact_drawer: bool, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.data.dark_mode;
        let cfg = &self.data.viethoa_ai_config;
        let bridge_stats = self.ai_bridge_handle.as_ref().map(|h| h.stats());
        let bridge_running = bridge_stats.as_ref().map(|s| s.running).unwrap_or(false);
        let bridge_url = self
            .ai_bridge_handle
            .as_ref()
            .map(|h| h.endpoint_url())
            .unwrap_or_else(|| format!("http://127.0.0.1:{}/translate", cfg.bridge_port));
        let bridge_url_copy = bridge_url.clone();

        div()
            .flex()
            .flex_col()
            .gap_2()
            .mt_1()
            .p_3()
            .rounded_lg()
            .bg(cx.theme().secondary.opacity(0.35))
            .border_1()
            .border_color(if bridge_running {
                cx.theme().success.opacity(0.45)
            } else {
                card_hairline_border(dark)
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(div().text_xs().font_semibold().child("Local AI Bridge"))
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_full()
                            .bg(if bridge_running {
                                cx.theme().success.opacity(0.16)
                            } else {
                                cx.theme().secondary
                            })
                            .text_xs()
                            .font_medium()
                            .text_color(if bridge_running {
                                cx.theme().success
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child(if bridge_running { "Đang chạy ●" } else { "Đang tắt" }),
                    ),
            )
            .when(!compact_drawer, |c| {
                c.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Biến động cơ dịch đang chọn thành server dịch real-time cục bộ (có cache) cho Unity XUnity.AutoTranslator."),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .w(px(80.))
                            .px_2()
                            .py_0p5()
                            .rounded_lg()
                            .bg(cx.theme().secondary)
                            .child(
                                Input::new(&self.ai_bridge_port_input)
                                    .appearance(false)
                                    .bordered(false),
                            ),
                    )
                    .child(
                        Button::new("vh-bridge-toggle")
                            .xsmall()
                            .when(!bridge_running, |b| b.outline())
                            .when(bridge_running, |b| b.danger())
                            .icon(if bridge_running {
                                IconName::Close
                            } else {
                                IconName::Play
                            })
                            .label(if bridge_running { "Tắt Bridge" } else { "Bật Bridge" })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_viethoa_ai_bridge(window, cx);
                            })),
                    )
                    .child(
                        Button::new("vh-bridge-copy-url")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Copy)
                            .label("Copy URL")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.copy_text(&bridge_url_copy, "URL Local AI Bridge", window, cx);
                            })),
                    )
                    .when(bridge_running, |r| {
                        r.child(
                            Button::new("vh-bridge-clear-cache")
                                .ghost()
                                .xsmall()
                                .icon(IconName::CircleX)
                                .label("Xóa cache")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.clear_viethoa_ai_bridge_cache(window, cx);
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(bridge_url),
                    )
                    .when_some(bridge_stats, |row, st| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!(
                                    "• {} yêu cầu • {} cache hit",
                                    st.total_requests, st.cache_hits
                                )),
                        )
                        .when_some(st.last_error, |r, err| {
                            r.child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().danger)
                                    .truncate()
                                    .child(format!("• Lỗi: {err}")),
                            )
                        })
                    }),
            )
            .into_any_element()
    }

    fn vhs_labeled_input(
        &self,
        label: &'static str,
        state: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground)
                    .child(label),
            )
            .child(
                div()
                    .px_2p5()
                    .py_1()
                    .rounded_lg()
                    .bg(cx.theme().secondary.opacity(0.8))
                    .child(
                        Input::new(state)
                            .appearance(false)
                            .bordered(false)
                            .cleanable(true),
                    ),
            )
            .into_any_element()
    }
}

fn vhs_section_title(
    title: &'static str,
    hint: &'static str,
    accent: Hsla,
    _cx: &Context<GameVaultApp>,
) -> gpui_kit::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px_1()
        .child(div().text_xs().font_semibold().child(title))
        .child(
            div()
                .px_1p5()
                .py_0p5()
                .rounded_full()
                .bg(accent.opacity(0.14))
                .text_xs()
                .text_color(accent)
                .child(hint),
        )
}
