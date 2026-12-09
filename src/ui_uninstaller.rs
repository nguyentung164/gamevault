use crate::models::format_bytes;
use crate::save_manager;
use crate::ui::GameVaultApp;
use crate::uninstaller::{
    self, DeepUninstallPlan, DeleteMode, UninstallCategory, UninstallConfidence, UninstallItem,
    UninstallProgress, UninstallReport, UninstallStage, UninstallTarget,
};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    progress::Progress,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    switch::Switch,
    tag::Tag,
};
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, MouseButton, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, black, div, img, prelude::FluentBuilder as _, px, relative,
};
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub enum UninstallModalState {
    Scanning {
        game_id: String,
        game_name: String,
        game_path: PathBuf,
        cover_path: Option<PathBuf>,
    },
    Review {
        plan: Box<DeepUninstallPlan>,
        cover_path: Option<PathBuf>,
        selected_ids: HashSet<String>,
        active_category_filter: Option<UninstallCategory>,
        delete_mode: DeleteMode,
        run_native_uninstaller: bool,
        backup_saves: bool,
        backup_registry: bool,
        kill_processes: bool,
        remove_from_library: bool,
        confirm_armed: bool,
    },
    Executing {
        game_name: String,
        cover_path: Option<PathBuf>,
        progress: UninstallProgress,
        logs: Vec<String>,
        delete_mode: DeleteMode,
    },
    Completed {
        report: Box<UninstallReport>,
        logs: Vec<String>,
        delete_mode: DeleteMode,
    },
}

fn category_icon(cat: UninstallCategory) -> IconName {
    match cat {
        UninstallCategory::GameDirectory => IconName::HardDrive,
        UninstallCategory::SaveData => IconName::FileText,
        UninstallCategory::AppDataAndConfig => IconName::Settings2,
        UninstallCategory::Shortcuts => IconName::ExternalLink,
        UninstallCategory::SystemHooks => IconName::Bell,
        UninstallCategory::Registry => IconName::SquareTerminal,
        UninstallCategory::GameVaultData => IconName::Inbox,
    }
}

fn category_accent(cat: UninstallCategory, cx: &Context<GameVaultApp>) -> Hsla {
    match cat {
        UninstallCategory::GameDirectory => cx.theme().danger,
        UninstallCategory::SaveData => cx.theme().warning,
        UninstallCategory::AppDataAndConfig => cx.theme().primary,
        UninstallCategory::Shortcuts => cx.theme().info,
        UninstallCategory::SystemHooks => cx.theme().danger,
        UninstallCategory::Registry => cx.theme().accent_foreground,
        UninstallCategory::GameVaultData => cx.theme().muted_foreground,
    }
}

impl GameVaultApp {
    pub fn render_uninstall_modal(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.uninstall_modal.as_ref()?;
        let is_executing = matches!(state, UninstallModalState::Executing { .. });
        let queue_remaining = self.uninstall_queue.len();

        let (step_idx, game_title, subtitle_path, cover_path, phase_badge_text, phase_badge_color) =
            match state {
                UninstallModalState::Scanning {
                    game_name,
                    game_path,
                    cover_path,
                    ..
                } => (
                    0usize,
                    game_name.clone(),
                    game_path.to_string_lossy().into_owned(),
                    cover_path.clone(),
                    "Đang quét tàn dư...".to_string(),
                    cx.theme().primary,
                ),
                UninstallModalState::Review {
                    plan, cover_path, ..
                } => (
                    1usize,
                    plan.game_name.clone(),
                    plan.game_path.to_string_lossy().into_owned(),
                    cover_path.clone(),
                    format!("Tìm thấy {} mục • {} ms", plan.items.len(), plan.scanned_ms),
                    cx.theme().warning,
                ),
                UninstallModalState::Executing {
                    game_name,
                    cover_path,
                    progress,
                    ..
                } => (
                    2usize,
                    game_name.clone(),
                    format!(
                        "Đang dọn {}/{} mục...",
                        progress.completed_items, progress.total_items
                    ),
                    cover_path.clone(),
                    format!("{:.0}%", progress.percent.clamp(0.0, 100.0)),
                    cx.theme().danger,
                ),
                UninstallModalState::Completed { report, .. } => (
                    3usize,
                    report.game_name.clone(),
                    format!(
                        "{} {} mục • Giải phóng {}",
                        if report.dry_run {
                            "[Dry-run] Mô phỏng"
                        } else {
                            "Đã dọn"
                        },
                        report.deleted_count,
                        format_bytes(report.freed_bytes)
                    ),
                    None,
                    if report.dry_run {
                        "Chạy thử (Dry-run)".to_string()
                    } else if report.failed_count == 0 {
                        "Hoàn tất sạch 100%".to_string()
                    } else {
                        format!("Hoàn tất ({} lỗi)", report.failed_count)
                    },
                    if report.dry_run {
                        cx.theme().info
                    } else if report.failed_count == 0 {
                        cx.theme().success
                    } else {
                        cx.theme().warning
                    },
                ),
            };

        let body: AnyElement = match state {
            UninstallModalState::Scanning { game_name, .. } => {
                self.render_uninstall_scanning_body(game_name, cx)
            }
            UninstallModalState::Review {
                plan,
                selected_ids,
                active_category_filter,
                delete_mode,
                run_native_uninstaller,
                backup_saves,
                backup_registry,
                kill_processes,
                remove_from_library,
                confirm_armed,
                ..
            } => self.render_uninstall_review_body(
                plan,
                selected_ids,
                *active_category_filter,
                *delete_mode,
                *run_native_uninstaller,
                *backup_saves,
                *backup_registry,
                *kill_processes,
                *remove_from_library,
                *confirm_armed,
                cx,
            ),
            UninstallModalState::Executing {
                progress,
                logs,
                delete_mode,
                ..
            } => self.render_uninstall_executing_body(progress, logs, *delete_mode, cx),
            UninstallModalState::Completed {
                report,
                logs,
                delete_mode,
            } => self.render_uninstall_completed_body(
                report,
                logs,
                *delete_mode,
                queue_remaining,
                cx,
            ),
        };

        let rescan_game_id: Option<String> = match state {
            UninstallModalState::Review { plan, .. } => Some(plan.game_id.clone()),
            _ => None,
        };

        let modal = div()
            .w_full()
            .max_w(px(800.))
            .max_h(relative(0.92))
            .bg(cx.theme().popover)
            .rounded_2xl()
            .shadow_2xl()
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // Modal Header
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .min_w_0()
                            .flex_1()
                            .child(
                                // Thumbnail / Crimson Icon Badge
                                if let Some(cov) = cover_path.filter(|p| p.is_file()) {
                                    div()
                                        .size(px(44.))
                                        .flex_shrink_0()
                                        .rounded_xl()
                                        .overflow_hidden()
                                        .border_1()
                                        .border_color(cx.theme().danger.opacity(0.4))
                                        .child(
                                            img(cov)
                                                .size(px(44.))
                                                .object_fit(ObjectFit::Cover),
                                        )
                                        .into_any_element()
                                } else {
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(44.))
                                        .flex_shrink_0()
                                        .rounded_xl()
                                        .bg(cx.theme().danger.opacity(0.15))
                                        .text_color(cx.theme().danger)
                                        .child(Icon::new(IconName::Delete).size(px(20.)))
                                        .into_any_element()
                                },
                            )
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
                                            .gap_2()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_bold()
                                                    .truncate()
                                                    .child(format!("Gỡ sâu — {game_title}")),
                                            )
                                            .child(
                                                div()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(phase_badge_color.opacity(0.15))
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(phase_badge_color)
                                                    .child(phase_badge_text),
                                            )
                                            .when(queue_remaining > 0, |el| {
                                                el.child(
                                                    Tag::secondary().small().child(format!(
                                                        "+{queue_remaining} trong hàng đợi"
                                                    )),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate()
                                            .child(subtitle_path),
                                    ),
                            ),
                    )
                    .when(!is_executing, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .when_some(rescan_game_id, |r, gid| {
                                    r.child(
                                        Button::new("uninstall-modal-rescan")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::RefreshCw)
                                            .label("Quét lại")
                                            .tooltip("Quét lại toàn bộ tàn dư & tiến trình đang chạy")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_deep_uninstall(gid.clone(), window, cx);
                                            })),
                                    )
                                })
                                .child(
                                    Button::new("uninstall-modal-close")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Close)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.close_deep_uninstall_modal(window, cx);
                                        })),
                                ),
                        )
                    }),
            )
            // 4-Step Visual Progress Stepper
            .child(self.render_uninstall_stepper(step_idx, cx))
            // Phase Content
            .child(body);

        let backdrop = div()
            .id("deep-uninstall-backdrop")
            .absolute()
            .inset_0()
            .bg(black().opacity(0.58))
            .flex()
            .items_center()
            .justify_center()
            .p_5()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    if !is_executing {
                        this.close_deep_uninstall_modal(window, cx);
                    }
                }),
            )
            .child(modal);

        Some(backdrop.into_any_element())
    }

    fn render_uninstall_stepper(&self, active_step: usize, cx: &Context<Self>) -> AnyElement {
        let steps = [
            "1. Quét tàn dư",
            "2. Chọn mục dọn",
            "3. Đang gỡ sạch",
            "4. Báo cáo",
        ];

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .p_1p5()
            .rounded_xl()
            .bg(cx.theme().background.opacity(0.65))
            .children(steps.into_iter().enumerate().map(|(idx, label)| {
                let is_done = idx < active_step;
                let is_active = idx == active_step;
                let accent = if is_done {
                    cx.theme().success
                } else if is_active {
                    if active_step == 2 {
                        cx.theme().danger
                    } else if active_step == 3 {
                        cx.theme().success
                    } else {
                        cx.theme().primary
                    }
                } else {
                    cx.theme().muted_foreground
                };

                div()
                    .flex_1()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap_1p5()
                    .py_1()
                    .px_2()
                    .rounded_lg()
                    .when(is_active, |el| {
                        el.bg(accent.opacity(0.14))
                            .border_1()
                            .border_color(accent.opacity(0.35))
                    })
                    .child(if is_done {
                        Icon::new(IconName::CircleCheck)
                            .xsmall()
                            .text_color(cx.theme().success)
                            .into_any_element()
                    } else if is_active && (active_step == 0 || active_step == 2) {
                        Spinner::new().xsmall().color(accent).into_any_element()
                    } else {
                        div()
                            .size(px(7.))
                            .rounded_full()
                            .bg(accent.opacity(if is_active { 1.0 } else { 0.35 }))
                            .into_any_element()
                    })
                    .child(
                        div()
                            .text_xs()
                            .when(is_active || is_done, |el| el.font_semibold())
                            .text_color(if is_active || is_done {
                                accent
                            } else {
                                cx.theme().muted_foreground
                            })
                            .truncate()
                            .child(label),
                    )
            }))
            .into_any_element()
    }

    fn render_uninstall_scanning_body(
        &self,
        game_name: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let scan_layers = [
            (
                IconName::HardDrive,
                "Thư mục cài đặt & trình gỡ gốc (unins000.exe / UninstallString)",
            ),
            (
                IconName::FileText,
                "Save game: Documents, My Games, Saved Games, RUNE / CODEX / Goldberg / Steam",
            ),
            (
                IconName::Settings2,
                "Cấu hình & Cache: AppData (Local, LocalLow, Roaming), ProgramData, CrashDumps",
            ),
            (
                IconName::ExternalLink,
                "Shortcut rác trên Desktop & Start Menu trỏ tới thư mục game",
            ),
            (
                IconName::Bell,
                "Hệ thống Windows: Firewall Rules, Scheduled Tasks, Xbox Game Bar, Volume Mixer & Startup",
            ),
            (
                IconName::SquareTerminal,
                "Windows Registry: Uninstall Entries, HKCU\\Software (kèm PE metadata), AppCompat, MuiCache, DirectX",
            ),
            (
                IconName::Inbox,
                "Ảnh bìa, icon & bộ nhớ đệm nội bộ trong GameVault",
            ),
        ];

        div()
            .flex()
            .flex_col()
            .gap_3()
            .py_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(Spinner::new().large().color(cx.theme().primary))
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(format!("Đang quét sâu toàn bộ dấu vết của \"{game_name}\"..."))
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Chưa có file hay Registry nào bị xóa ở bước này — bạn sẽ xem trước toàn bộ danh sách."),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .p_3()
                    .rounded_xl()
                    .bg(cx.theme().group_box)
                    .children(scan_layers.into_iter().map(|(icon, text)| {
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(Icon::new(icon).xsmall().text_color(cx.theme().primary))
                            .child(text)
                    })),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_uninstall_review_body(
        &self,
        plan: &DeepUninstallPlan,
        selected_ids: &HashSet<String>,
        active_category_filter: Option<UninstallCategory>,
        delete_mode: DeleteMode,
        run_native_uninstaller: bool,
        backup_saves: bool,
        backup_registry: bool,
        kill_processes: bool,
        remove_from_library: bool,
        confirm_armed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected_count = plan
            .items
            .iter()
            .filter(|it| selected_ids.contains(&it.id))
            .count();
        let selected_bytes: u64 = plan
            .items
            .iter()
            .filter(|it| selected_ids.contains(&it.id))
            .fold(0u64, |acc, it| acc.saturating_add(it.size_bytes));
        let selected_reg_count = plan
            .items
            .iter()
            .filter(|it| {
                selected_ids.contains(&it.id)
                    && matches!(
                        it.category,
                        UninstallCategory::Registry | UninstallCategory::SystemHooks
                    )
            })
            .count();
        let selected_admin_count = plan
            .items
            .iter()
            .filter(|it| selected_ids.contains(&it.id) && it.requires_admin)
            .count();
        let has_selected_saves = plan.items.iter().any(|it| {
            selected_ids.contains(&it.id) && it.category == UninstallCategory::SaveData
        });
        let has_selected_reg = plan.items.iter().any(|it| {
            selected_ids.contains(&it.id)
                && matches!(
                    it.target,
                    UninstallTarget::RegistryKey { .. } | UninstallTarget::RegistryValue { .. }
                )
        });
        let pe_label: Option<String> = match (
            plan.pe_identity.company_name.as_deref(),
            plan.pe_identity.product_name.as_deref(),
        ) {
            (Some(c), Some(p)) => Some(format!("PE: {c} • {p}")),
            (Some(c), None) => Some(format!("PE Hãng: {c}")),
            (None, Some(p)) => Some(format!("PE Sản phẩm: {p}")),
            (None, None) => None,
        };

        // Visible items filtered by category tab
        let visible_items: Vec<&UninstallItem> = plan
            .items
            .iter()
            .filter(|it| active_category_filter.is_none_or(|c| it.category == c))
            .collect();

        // Storage breakdown segments for visual bar
        let mut cat_bytes: Vec<(UninstallCategory, u64)> = UninstallCategory::ALL
            .iter()
            .filter_map(|&cat| {
                let bytes = plan
                    .items
                    .iter()
                    .filter(|it| it.category == cat && selected_ids.contains(&it.id))
                    .fold(0u64, |a, b| a.saturating_add(b.size_bytes));
                (bytes > 0).then_some((cat, bytes))
            })
            .collect();
        cat_bytes.sort_by(|a, b| b.1.cmp(&a.1));

        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .min_h_0()
            .flex_1()
            // 1. Summary KPI Row
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(self.render_kpi_card(
                        "Mục sẽ dọn",
                        format!("{selected_count} / {}", plan.items.len()),
                        cx.theme().primary,
                        IconName::Check,
                        cx,
                    ))
                    .child(self.render_kpi_card(
                        "Giải phóng",
                        format_bytes(selected_bytes),
                        cx.theme().danger,
                        IconName::HardDrive,
                        cx,
                    ))
                    .child(self.render_kpi_card(
                        "Registry / Hệ thống",
                        format!("{selected_reg_count} mục"),
                        cx.theme().accent_foreground,
                        IconName::SquareTerminal,
                        cx,
                    ))
                    .child(self.render_kpi_card(
                        "Quyền Admin",
                        if selected_admin_count == 0 {
                            "Không cần UAC".to_string()
                        } else {
                            format!("UAC ({selected_admin_count} mục)")
                        },
                        if selected_admin_count == 0 {
                            cx.theme().success
                        } else {
                            cx.theme().warning
                        },
                        if selected_admin_count == 0 {
                            IconName::CircleCheck
                        } else {
                            IconName::TriangleAlert
                        },
                        cx,
                    )),
            )
            // Visual Space Breakdown Bar
            .when(selected_bytes > 0 && !cat_bytes.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .w_full()
                                .h(px(7.))
                                .rounded_full()
                                .overflow_hidden()
                                .bg(cx.theme().secondary)
                                .flex()
                                .flex_row()
                                .children(cat_bytes.iter().map(|&(cat, bytes)| {
                                    let frac = (bytes as f32 / selected_bytes as f32).clamp(0.02, 1.0);
                                    div()
                                        .h_full()
                                        .w(relative(frac))
                                        .bg(category_accent(cat, cx))
                                })),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap_3()
                                .children(cat_bytes.iter().map(|&(cat, bytes)| {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(
                                            div()
                                                .size(px(7.))
                                                .rounded_full()
                                                .bg(category_accent(cat, cx)),
                                        )
                                        .child(format!(
                                            "{}: {}",
                                            cat.short_label(),
                                            format_bytes(bytes)
                                        ))
                                })),
                        ),
                )
            })
            // Running Process Warning Callout
            .when(!plan.running_processes.is_empty(), |el| {
                let proc_names = plan
                    .running_processes
                    .iter()
                    .map(|p| format!("{} (PID {})", p.name, p.pid))
                    .collect::<Vec<_>>()
                    .join(", ");
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded_xl()
                        .bg(cx.theme().danger.opacity(0.11))
                        .border_1()
                        .border_color(cx.theme().danger.opacity(0.35))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    Icon::new(IconName::TriangleAlert)
                                        .small()
                                        .text_color(cx.theme().danger),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(cx.theme().danger)
                                                .child("Game đang chạy! Cần đóng tiến trình để gỡ sạch"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .truncate()
                                                .child(proc_names),
                                        ),
                                ),
                        )
                        .child(
                            Switch::new("uninstall-kill-procs")
                                .checked(kill_processes)
                                .label("Tự động đóng")
                                .small()
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    if let Some(UninstallModalState::Review {
                                        kill_processes,
                                        ..
                                    }) = &mut this.uninstall_modal
                                    {
                                        *kill_processes = *checked;
                                        cx.notify();
                                    }
                                })),
                        ),
                )
            })
            // Steam Library Installation Banner (Mole-style Package Manager Hand-off)
            .when_some(plan.steam_install.as_ref(), |el, steam| {
                let steam_uri = steam.steam_uninstall_uri.clone();
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded_xl()
                        .bg(cx.theme().info.opacity(0.11))
                        .border_1()
                        .border_color(cx.theme().info.opacity(0.32))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    Icon::new(IconName::Info)
                                        .small()
                                        .text_color(cx.theme().info),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .truncate()
                                                .child(format!(
                                                    "Game cài trong thư viện Steam (AppID {})",
                                                    steam.appid
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .truncate()
                                                .child(
                                                    "Có thể gọi Steam gỡ trước rồi Quét lại, hoặc để GameVault dọn luôn appmanifest + Shader Cache.",
                                                ),
                                        ),
                                ),
                        )
                        .child(
                            Button::new("uninstall-open-steam-uri")
                                .outline()
                                .xsmall()
                                .icon(IconName::ExternalLink)
                                .label("Mở Steam Uninstall")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_target(&steam_uri, window, cx);
                                })),
                        ),
                )
            })
            // PE Exact Binary Evidence Badge (if detected from .exe)
            .when_some(pe_label, |el, txt| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(Icon::new(IconName::File).xsmall().text_color(cx.theme().primary))
                        .child(format!(
                            "Nhận diện nhị phân (.exe): {txt} — tự động khớp chính xác AppData & Registry theo hãng/sản phẩm"
                        )),
                )
            })
            // Native Uninstaller Banner (if found)
            .when_some(plan.native_uninstaller.as_ref(), |el, native| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded_xl()
                        .bg(cx.theme().primary.opacity(0.09))
                        .border_1()
                        .border_color(cx.theme().primary.opacity(0.28))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    Icon::new(IconName::Settings)
                                        .small()
                                        .text_color(cx.theme().primary),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .truncate()
                                                .child(format!(
                                                    "Tìm thấy trình gỡ gốc: {}",
                                                    native.display_name
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .truncate()
                                                .child(format!(
                                                    "{} • Chạy trước rồi GameVault dọn nốt phần thừa",
                                                    native.source
                                                )),
                                        ),
                                ),
                        )
                        .child(
                            Switch::new("uninstall-run-native")
                                .checked(run_native_uninstaller)
                                .label("Chạy trước")
                                .small()
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    if let Some(UninstallModalState::Review {
                                        run_native_uninstaller,
                                        ..
                                    }) = &mut this.uninstall_modal
                                    {
                                        *run_native_uninstaller = *checked;
                                        cx.notify();
                                    }
                                })),
                        ),
                )
            })
            // Category Filter Pills + Quick Select Controls
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .child(self.render_category_filter_pill(
                                "Tất cả",
                                plan.items.len(),
                                None,
                                active_category_filter.is_none(),
                                cx,
                            ))
                            .children(UninstallCategory::ALL.into_iter().filter_map(|cat| {
                                let count = plan.items.iter().filter(|i| i.category == cat).count();
                                if count == 0 {
                                    return None;
                                }
                                Some(self.render_category_filter_pill(
                                    cat.short_label(),
                                    count,
                                    Some(cat),
                                    active_category_filter == Some(cat),
                                    cx,
                                ))
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("uninstall-sel-all")
                                    .ghost()
                                    .xsmall()
                                    .label("Chọn hết")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(UninstallModalState::Review {
                                            plan,
                                            selected_ids,
                                            confirm_armed,
                                            ..
                                        }) = &mut this.uninstall_modal
                                        {
                                            *selected_ids =
                                                plan.items.iter().map(|i| i.id.clone()).collect();
                                            *confirm_armed = false;
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                Button::new("uninstall-sel-safe")
                                    .ghost()
                                    .xsmall()
                                    .label("Mặc định")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(UninstallModalState::Review {
                                            plan,
                                            selected_ids,
                                            confirm_armed,
                                            ..
                                        }) = &mut this.uninstall_modal
                                        {
                                            *selected_ids = plan.default_selected_ids();
                                            *confirm_armed = false;
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                Button::new("uninstall-sel-none")
                                    .ghost()
                                    .xsmall()
                                    .label("Bỏ chọn")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(UninstallModalState::Review {
                                            selected_ids,
                                            confirm_armed,
                                            ..
                                        }) = &mut this.uninstall_modal
                                        {
                                            selected_ids.clear();
                                            *confirm_armed = false;
                                            cx.notify();
                                        }
                                    })),
                            ),
                    ),
            )
            // Scrollable Leftover Items List (responsive height so footer never clips at 760x540)
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex_1()
                    .min_h(px(140.))
                    .max_h(px(260.))
                    .rounded_xl()
                    .bg(cx.theme().group_box)
                    .border_1()
                    .border_color(cx.theme().border.opacity(0.45))
                    .overflow_hidden()
                    .child(
                        div()
                            .id("uninstall-items-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.uninstall_scroll)
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .when(visible_items.is_empty(), |el| {
                                el.child(
                                    div()
                                        .py_8()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Không có mục nào trong nhóm này."),
                                )
                            })
                            .children(visible_items.into_iter().enumerate().map(|(idx, item)| {
                                let checked = selected_ids.contains(&item.id);
                                self.render_uninstall_item_row(idx, item, checked, cx)
                            })),
                    )
                    .vertical_scrollbar(&self.uninstall_scroll),
            )
            // Delete Mode + Safety Options Panel
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded_xl()
                    .bg(cx.theme().background.opacity(0.6))
                    .border_1()
                    .border_color(cx.theme().border.opacity(0.35))
                    // Delete mode selector
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground)
                                    .child("Chế độ xóa file:"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .child(self.render_delete_mode_pill(
                                        "mode-perm",
                                        DeleteMode::Permanent,
                                        delete_mode == DeleteMode::Permanent,
                                        cx,
                                    ))
                                    .child(self.render_delete_mode_pill(
                                        "mode-trash",
                                        DeleteMode::RecycleBin,
                                        delete_mode == DeleteMode::RecycleBin,
                                        cx,
                                    )),
                            ),
                    )
                    // Safety switches
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_4()
                            .when(has_selected_saves, |el| {
                                el.child(
                                    Checkbox::new("uninstall-opt-backup-save")
                                        .checked(backup_saves)
                                        .label("Sao lưu Save (.zip) trước khi xóa")
                                        .small()
                                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                            if let Some(UninstallModalState::Review {
                                                backup_saves,
                                                ..
                                            }) = &mut this.uninstall_modal
                                            {
                                                *backup_saves = *checked;
                                                cx.notify();
                                            }
                                        })),
                                )
                            })
                            .when(has_selected_reg, |el| {
                                el.child(
                                    Checkbox::new("uninstall-opt-backup-reg")
                                        .checked(backup_registry)
                                        .label("Xuất backup Registry (.reg)")
                                        .small()
                                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                            if let Some(UninstallModalState::Review {
                                                backup_registry,
                                                ..
                                            }) = &mut this.uninstall_modal
                                            {
                                                *backup_registry = *checked;
                                                cx.notify();
                                            }
                                        })),
                                )
                            })
                            .child(
                                Checkbox::new("uninstall-opt-remove-lib")
                                    .checked(remove_from_library)
                                    .label("Xóa khỏi thư viện GameVault")
                                    .small()
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        if let Some(UninstallModalState::Review {
                                            remove_from_library,
                                            ..
                                        }) = &mut this.uninstall_modal
                                        {
                                            *remove_from_library = *checked;
                                            cx.notify();
                                        }
                                    })),
                            ),
                    ),
            )
            // Footer Actions with 2-Step Safe Confirm
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().border.opacity(0.45))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(if delete_mode == DeleteMode::Permanent {
                                        cx.theme().danger
                                    } else {
                                        cx.theme().foreground
                                    })
                                    .child(format!(
                                        "Đã chọn {selected_count} mục • Giải phóng {}",
                                        format_bytes(selected_bytes)
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(if confirm_armed {
                                        if delete_mode == DeleteMode::Permanent {
                                            "Bấm thêm lần nữa để XÓA VĨNH VIỄN (không thể hoàn tác)!"
                                        } else {
                                            "Bấm thêm lần nữa để bắt đầu gỡ sâu!"
                                        }
                                    } else {
                                        "Registry sẽ được backup tự động nếu tùy chọn ở trên đang bật."
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("uninstall-cancel-btn")
                                    .ghost()
                                    .small()
                                    .label(if confirm_armed { "Quay lại" } else { "Hủy" })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if confirm_armed {
                                            if let Some(UninstallModalState::Review {
                                                confirm_armed,
                                                ..
                                            }) = &mut this.uninstall_modal
                                            {
                                                *confirm_armed = false;
                                                cx.notify();
                                            }
                                        } else {
                                            this.close_deep_uninstall_modal(window, cx);
                                        }
                                    })),
                            )
                            .child(
                                Button::new("uninstall-dryrun-btn")
                                    .outline()
                                    .small()
                                    .disabled(selected_count == 0)
                                    .icon(IconName::Eye)
                                    .label("Chạy thử")
                                    .tooltip(
                                        "Dry-run kiểu Mole: mô phỏng toàn bộ quy trình kiểm tra an toàn mà KHÔNG xóa file hay Registry nào",
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.execute_deep_uninstall_now(true, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("uninstall-confirm-btn")
                                    .danger()
                                    .small()
                                    .disabled(selected_count == 0 && !remove_from_library)
                                    .icon(if confirm_armed {
                                        IconName::TriangleAlert
                                    } else {
                                        IconName::Delete
                                    })
                                    .label(if confirm_armed {
                                        if delete_mode == DeleteMode::Permanent {
                                            format!("XÁC NHẬN XÓA VĨNH VIỄN ({selected_count} mục)")
                                        } else {
                                            format!("XÁC NHẬN GỠ SÂU ({selected_count} mục)")
                                        }
                                    } else {
                                        format!("Gỡ sâu ({selected_count} mục)...")
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if !confirm_armed {
                                            if let Some(UninstallModalState::Review {
                                                confirm_armed,
                                                ..
                                            }) = &mut this.uninstall_modal
                                            {
                                                *confirm_armed = true;
                                                cx.notify();
                                            }
                                        } else {
                                            this.execute_deep_uninstall_now(false, window, cx);
                                        }
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_uninstall_item_row(
        &self,
        idx: usize,
        item: &UninstallItem,
        checked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let accent = category_accent(item.category, cx);
        let item_id = item.id.clone();
        let item_id_cb = item.id.clone();
        let open_path: Option<String> = match &item.target {
            UninstallTarget::Path(p) => {
                if p.is_dir() {
                    Some(p.to_string_lossy().into_owned())
                } else {
                    p.parent().map(|par| par.to_string_lossy().into_owned())
                }
            }
            _ => None,
        };
        let right_size = match &item.target {
            UninstallTarget::Path(_) => format_bytes(item.size_bytes),
            UninstallTarget::RegistryKey { .. } => "Reg Key".to_string(),
            UninstallTarget::RegistryValue { .. } => "Reg Value".to_string(),
            UninstallTarget::ScheduledTask(_) => "Task".to_string(),
        };

        div()
            .id(SharedString::from(format!("uninstall-row-{idx}")))
            .flex()
            .flex_row()
            .items_start()
            .gap_2()
            .px_2p5()
            .py_2()
            .rounded_lg()
            .cursor_pointer()
            .bg(if checked {
                accent.opacity(0.07)
            } else {
                cx.theme().background.opacity(0.35)
            })
            .border_1()
            .border_color(if checked {
                accent.opacity(0.28)
            } else {
                cx.theme().border.opacity(0.2)
            })
            .hover(|s| s.bg(accent.opacity(0.11)))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(UninstallModalState::Review {
                    selected_ids,
                    confirm_armed,
                    ..
                }) = &mut this.uninstall_modal
                {
                    if !selected_ids.remove(&item_id) {
                        selected_ids.insert(item_id.clone());
                    }
                    *confirm_armed = false;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .pt_0p5()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Checkbox::new(SharedString::from(format!("uninstall-cb-{idx}")))
                            .checked(checked)
                            .small()
                            .on_click(cx.listener(move |this, is_on: &bool, _, cx| {
                                if let Some(UninstallModalState::Review {
                                    selected_ids,
                                    confirm_armed,
                                    ..
                                }) = &mut this.uninstall_modal
                                {
                                    if *is_on {
                                        selected_ids.insert(item_id_cb.clone());
                                    } else {
                                        selected_ids.remove(&item_id_cb);
                                    }
                                    *confirm_armed = false;
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(26.))
                    .flex_shrink_0()
                    .rounded_lg()
                    .bg(accent.opacity(0.14))
                    .text_color(accent)
                    .child(Icon::new(category_icon(item.category)).xsmall()),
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
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_wrap()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .truncate()
                                    .child(item.label.clone()),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .text_xs()
                                    .font_medium()
                                    .bg(if item.confidence == UninstallConfidence::High {
                                        cx.theme().success.opacity(0.14)
                                    } else {
                                        cx.theme().warning.opacity(0.16)
                                    })
                                    .text_color(if item.confidence == UninstallConfidence::High {
                                        cx.theme().success
                                    } else {
                                        cx.theme().warning
                                    })
                                    .child(item.confidence.label()),
                            )
                            .when(item.requires_admin, |el| {
                                el.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_sm()
                                        .text_xs()
                                        .font_medium()
                                        .bg(cx.theme().danger.opacity(0.14))
                                        .text_color(cx.theme().danger)
                                        .child("Admin"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(item.detail.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground.opacity(0.8))
                            .truncate()
                            .child(item.reason.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .flex_shrink_0()
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(cx.theme().secondary)
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child(right_size),
                    )
                    .when_some(open_path, |el, folder| {
                        el.child(
                            div()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "uninstall-open-{idx}"
                                    )))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::FolderOpen)
                                    .tooltip("Mở vị trí trong Explorer")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_target(&folder, window, cx);
                                    })),
                                ),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_uninstall_executing_body(
        &self,
        progress: &UninstallProgress,
        logs: &[String],
        delete_mode: DeleteMode,
        cx: &Context<Self>,
    ) -> AnyElement {
        let stage_label = match &progress.stage {
            UninstallStage::KillingProcesses => "Đang đóng tiến trình game đang chạy...".to_string(),
            UninstallStage::BackingUpSaves => "Đang nén sao lưu Save game (.zip)...".to_string(),
            UninstallStage::BackingUpRegistry => "Đang xuất bản sao lưu Registry (.reg)...".to_string(),
            UninstallStage::RunningNativeUninstaller => {
                "Đang chạy trình gỡ cài đặt gốc của game (hãy thao tác nếu có cửa sổ hiện lên)..."
                    .to_string()
            }
            UninstallStage::CleaningItem {
                index,
                total,
                label,
                ..
            } => format!("Đang dọn ({index}/{total}): {label}"),
            UninstallStage::ElevatingAdminCleanup { count } => {
                format!("Đang xin quyền Administrator (UAC) để dọn {count} mục hệ thống...")
            }
            UninstallStage::PruningEmptyShells => {
                "Đang dọn các thư mục/key cha trống rỗng còn sót...".to_string()
            }
            UninstallStage::Finalizing => "Đang hoàn tất & cập nhật thư viện...".to_string(),
        };

        let active_stage_ord: u8 = match &progress.stage {
            UninstallStage::KillingProcesses => 0,
            UninstallStage::BackingUpSaves | UninstallStage::BackingUpRegistry => 1,
            UninstallStage::RunningNativeUninstaller => 2,
            UninstallStage::CleaningItem { .. } => 3,
            UninstallStage::ElevatingAdminCleanup { .. } => 4,
            UninstallStage::PruningEmptyShells => 5,
            UninstallStage::Finalizing => 6,
        };

        let pipeline = [
            (0u8, "Đóng tiến trình"),
            (1u8, "Sao lưu an toàn"),
            (2u8, "Uninstaller gốc"),
            (3u8, "Dọn file & Registry"),
            (4u8, "Quyền Admin (nếu cần)"),
            (5u8, "Dọn vỏ rỗng"),
            (6u8, "Hoàn tất"),
        ];

        div()
            .flex()
            .flex_col()
            .gap_3()
            .py_2()
            // Live Progress Hero Card
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .p_4()
                    .rounded_xl()
                    .bg(cx.theme().danger.opacity(0.08))
                    .border_1()
                    .border_color(cx.theme().danger.opacity(0.3))
                    .child(
                        div()
                            .flex()
                            .flex_row()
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
                                    .child(Spinner::new().small().color(cx.theme().danger))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .truncate()
                                            .child(stage_label),
                                    ),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .font_bold()
                                    .text_color(cx.theme().danger)
                                    .child(format!("{:.0}%", progress.percent.clamp(0.0, 100.0))),
                            ),
                    )
                    .child(
                        Progress::new("deep-uninstall-progress-bar")
                            .small()
                            .color(cx.theme().danger)
                            .value(progress.percent.clamp(0.0, 100.0)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "Tiến độ: {} / {} mục ({})",
                                progress.completed_items,
                                progress.total_items,
                                delete_mode.label()
                            ))
                            .child(
                                div()
                                    .font_semibold()
                                    .text_color(cx.theme().success)
                                    .child(format!(
                                        "Đã giải phóng: {}",
                                        format_bytes(progress.freed_bytes)
                                    )),
                            ),
                    ),
            )
            // Visual Stage Pipeline Pills
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_1p5()
                    .children(pipeline.into_iter().map(|(ord, name)| {
                        let done = ord < active_stage_ord;
                        let current = ord == active_stage_ord;
                        let col = if done {
                            cx.theme().success
                        } else if current {
                            cx.theme().danger
                        } else {
                            cx.theme().muted_foreground
                        };
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_1()
                            .rounded_lg()
                            .bg(if done || current {
                                col.opacity(0.13)
                            } else {
                                cx.theme().group_box
                            })
                            .text_xs()
                            .when(done || current, |el| el.font_medium())
                            .text_color(col)
                            .child(if done {
                                Icon::new(IconName::CircleCheck)
                                    .xsmall()
                                    .text_color(col)
                                    .into_any_element()
                            } else if current {
                                Spinner::new().xsmall().color(col).into_any_element()
                            } else {
                                div()
                                    .size(px(6.))
                                    .rounded_full()
                                    .bg(col.opacity(0.4))
                                    .into_any_element()
                            })
                            .child(name)
                    })),
            )
            // Live Activity Console Log
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child("Nhật ký dọn dẹp trực tiếp"),
                    )
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(190.))
                            .rounded_xl()
                            .bg(cx.theme().background)
                            .border_1()
                            .border_color(cx.theme().border.opacity(0.45))
                            .overflow_hidden()
                            .child(
                                div()
                                    .id("uninstall-live-log-scroll")
                                    .size_full()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.uninstall_scroll)
                                    .p_3()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .children(logs.iter().rev().take(60).rev().map(|line| {
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!("› {line}"))
                                    })),
                            )
                            .vertical_scrollbar(&self.uninstall_scroll),
                    ),
            )
            .into_any_element()
    }

    fn render_uninstall_completed_body(
        &self,
        report: &UninstallReport,
        _logs: &[String],
        delete_mode: DeleteMode,
        queue_remaining: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let all_clean = report.failed_count == 0;
        let is_dry_run = report.dry_run;
        let report_game_id = report.game_id.clone();
        let hero_color = if is_dry_run {
            cx.theme().info
        } else if all_clean {
            cx.theme().success
        } else {
            cx.theme().warning
        };
        let elapsed_str = if report.elapsed_ms < 1000 {
            format!("{} ms", report.elapsed_ms)
        } else {
            format!("{:.1}s", report.elapsed_ms as f64 / 1000.0)
        };
        let has_save_backups = !report.saved_backup_paths.is_empty();
        let reg_backup_dir = report
            .registry_backup_path
            .as_ref()
            .and_then(|p| p.parent())
            .map(|p| p.to_string_lossy().into_owned());
        let save_backup_dir = save_manager::backups_root_dir()
            .to_string_lossy()
            .into_owned();

        div()
            .flex()
            .flex_col()
            .gap_3()
            // Hero Status Card
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .p_3p5()
                    .rounded_xl()
                    .bg(hero_color.opacity(0.11))
                    .border_1()
                    .border_color(hero_color.opacity(0.35))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(38.))
                            .flex_shrink_0()
                            .rounded_xl()
                            .bg(hero_color.opacity(0.18))
                            .text_color(hero_color)
                            .child(
                                Icon::new(if all_clean {
                                    IconName::CircleCheck
                                } else {
                                    IconName::TriangleAlert
                                })
                                .size(px(20.)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_bold()
                                    .text_color(hero_color)
                                    .child(if is_dry_run {
                                        format!(
                                            "[DRY-RUN] Mô phỏng gỡ \"{}\" hoàn tất (chưa xóa dữ liệu thật)",
                                            report.game_name
                                        )
                                    } else if all_clean {
                                        format!("Đã gỡ sạch hoàn toàn \"{}\"!", report.game_name)
                                    } else {
                                        format!(
                                            "Hoàn tất gỡ \"{}\" ({} mục không thể xóa)",
                                            report.game_name, report.failed_count
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!(
                                        "{} • {}{}",
                                        delete_mode.label(),
                                        if is_dry_run {
                                            "Mọi kiểm tra an toàn đều hợp lệ"
                                        } else if report.admin_elevation_used {
                                            "Đã sử dụng quyền Admin (UAC)"
                                        } else {
                                            "Không cần nâng quyền UAC"
                                        },
                                        if report.pruned_empty_parents > 0 {
                                            format!(
                                                " • Đã dọn thêm {} thư mục/key cha rỗng",
                                                report.pruned_empty_parents
                                            )
                                        } else {
                                            String::new()
                                        }
                                    )),
                            ),
                    ),
            )
            // 4 KPI Cards
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(self.render_kpi_card(
                        "Đã xóa sạch",
                        format!("{} mục", report.deleted_count),
                        cx.theme().success,
                        IconName::CircleCheck,
                        cx,
                    ))
                    .child(self.render_kpi_card(
                        "Giải phóng",
                        format_bytes(report.freed_bytes),
                        cx.theme().primary,
                        IconName::HardDrive,
                        cx,
                    ))
                    .child(self.render_kpi_card(
                        "Thời gian",
                        elapsed_str,
                        cx.theme().info,
                        IconName::RefreshCw,
                        cx,
                    ))
                    .child(self.render_kpi_card(
                        "Lỗi",
                        format!("{} mục", report.failed_count),
                        if report.failed_count == 0 {
                            cx.theme().muted_foreground
                        } else {
                            cx.theme().danger
                        },
                        IconName::CircleAlert,
                        cx,
                    )),
            )
            // Backup Links Bar (if backups created)
            .when(has_save_backups || reg_backup_dir.is_some(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .p_2p5()
                        .rounded_xl()
                        .bg(cx.theme().group_box)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_medium()
                                .text_color(cx.theme().success)
                                .child(Icon::new(IconName::CircleCheck).xsmall())
                                .child("Bản sao lưu an toàn đã được tạo:"),
                        )
                        .when(has_save_backups, |b| {
                            let dir = save_backup_dir.clone();
                            b.child(
                                Button::new("uninstall-open-save-bkp")
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::FolderOpen)
                                    .label(format!(
                                        "Backup Save ({})",
                                        report.saved_backup_paths.len()
                                    ))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_target(&dir, window, cx);
                                    })),
                            )
                        })
                        .when_some(reg_backup_dir, |b, dir| {
                            b.child(
                                Button::new("uninstall-open-reg-bkp")
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::FolderOpen)
                                    .label("Backup Registry (.reg)")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_target(&dir, window, cx);
                                    })),
                            )
                        }),
                )
            })
            // Per-Item Detailed Audit List
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(210.))
                    .rounded_xl()
                    .bg(cx.theme().group_box)
                    .border_1()
                    .border_color(cx.theme().border.opacity(0.45))
                    .overflow_hidden()
                    .child(
                        div()
                            .id("uninstall-report-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.uninstall_scroll)
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(report.results.iter().map(|res| {
                                let (icon, col, badge_txt) = if !res.success {
                                    (IconName::CircleX, cx.theme().danger, "Lỗi".to_string())
                                } else if res.skipped_already_gone {
                                    (
                                        IconName::CircleCheck,
                                        cx.theme().muted_foreground,
                                        "Đã gỡ bởi uninstaller gốc".to_string(),
                                    )
                                } else if res.freed_bytes > 0 {
                                    (
                                        IconName::CircleCheck,
                                        cx.theme().success,
                                        format_bytes(res.freed_bytes),
                                    )
                                } else {
                                    (
                                        IconName::CircleCheck,
                                        cx.theme().success,
                                        "Đã xóa".to_string(),
                                    )
                                };

                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded_lg()
                                    .bg(cx.theme().background.opacity(0.45))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .min_w_0()
                                            .flex_1()
                                            .child(Icon::new(icon).xsmall().text_color(col))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_medium()
                                                            .truncate()
                                                            .child(res.label.clone()),
                                                    )
                                                    .when_some(res.error.clone(), |e, err| {
                                                        e.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(cx.theme().danger)
                                                                .truncate()
                                                                .child(err),
                                                        )
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .flex_shrink_0()
                                            .text_color(col)
                                            .child(badge_txt),
                                    )
                            })),
                    )
                    .vertical_scrollbar(&self.uninstall_scroll),
            )
            // Footer
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().border.opacity(0.45))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "Backup Registry được lưu tại: {}",
                                uninstaller::uninstall_backups_dir().display()
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .when(is_dry_run, |el| {
                                el.child(
                                    Button::new("uninstall-dryrun-proceed")
                                        .danger()
                                        .small()
                                        .icon(IconName::Delete)
                                        .label("Quay lại & Gỡ thật...")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_deep_uninstall(
                                                report_game_id.clone(),
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                            })
                            .when(!is_dry_run && queue_remaining > 0, |el| {
                                el.child(
                                    Button::new("uninstall-next-queue")
                                        .primary()
                                        .small()
                                        .icon(IconName::ArrowRight)
                                        .label(format!(
                                            "Gỡ game tiếp theo (còn {queue_remaining})"
                                        ))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.continue_next_queued_uninstall(window, cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new("uninstall-done-close")
                                    .primary()
                                    .small()
                                    .label(if is_dry_run {
                                        "Đóng"
                                    } else if queue_remaining > 0 {
                                        "Dừng & Đóng"
                                    } else {
                                        "Hoàn tất & Đóng"
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_deep_uninstall_modal(window, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_kpi_card(
        &self,
        title: &'static str,
        value: String,
        accent: Hsla,
        icon: IconName,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2p5()
            .py_2()
            .rounded_xl()
            .bg(cx.theme().group_box)
            .border_1()
            .border_color(cx.theme().border.opacity(0.35))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .flex_shrink_0()
                    .rounded_lg()
                    .bg(accent.opacity(0.14))
                    .text_color(accent)
                    .child(Icon::new(icon).xsmall()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_bold()
                            .text_color(cx.theme().foreground)
                            .truncate()
                            .child(value),
                    ),
            )
            .into_any_element()
    }

    fn render_category_filter_pill(
        &self,
        label: &'static str,
        count: usize,
        cat: Option<UninstallCategory>,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pill_id = match cat {
            None => "uninstall-cat-all".to_string(),
            Some(c) => format!("uninstall-cat-{c:?}"),
        };
        div()
            .id(SharedString::from(pill_id))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .rounded_lg()
            .cursor_pointer()
            .text_xs()
            .when(active, |el| {
                el.bg(cx.theme().primary.opacity(0.18))
                    .text_color(cx.theme().primary)
                    .font_semibold()
            })
            .when(!active, |el| {
                el.bg(cx.theme().group_box)
                    .text_color(cx.theme().muted_foreground)
                    .hover(|s| s.text_color(cx.theme().foreground))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(UninstallModalState::Review {
                    active_category_filter,
                    ..
                }) = &mut this.uninstall_modal
                {
                    *active_category_filter = cat;
                    cx.notify();
                }
            }))
            .child(label)
            .child(
                div()
                    .px_1()
                    .rounded_sm()
                    .bg(cx.theme().background.opacity(0.5))
                    .text_xs()
                    .child(count.to_string()),
            )
            .into_any_element()
    }

    fn render_delete_mode_pill(
        &self,
        id: &'static str,
        mode: DeleteMode,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let accent = if mode == DeleteMode::Permanent {
            cx.theme().danger
        } else {
            cx.theme().primary
        };
        div()
            .id(id)
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .px_2p5()
            .py_1()
            .rounded_lg()
            .cursor_pointer()
            .text_xs()
            .when(active, |el| {
                el.bg(accent.opacity(0.16))
                    .border_1()
                    .border_color(accent.opacity(0.45))
                    .text_color(accent)
                    .font_semibold()
            })
            .when(!active, |el| {
                el.bg(cx.theme().group_box)
                    .border_1()
                    .border_color(cx.theme().border.opacity(0.3))
                    .text_color(cx.theme().muted_foreground)
                    .hover(|s| s.text_color(cx.theme().foreground))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(UninstallModalState::Review {
                    delete_mode,
                    confirm_armed,
                    ..
                }) = &mut this.uninstall_modal
                {
                    *delete_mode = mode;
                    *confirm_armed = false;
                    cx.notify();
                }
            }))
            .child(
                Icon::new(if mode == DeleteMode::Permanent {
                    IconName::Delete
                } else {
                    IconName::Inbox
                })
                .xsmall(),
            )
            .child(mode.label())
            .into_any_element()
    }
}
