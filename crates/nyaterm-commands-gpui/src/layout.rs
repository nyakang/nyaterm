use nyaterm_core::QuickCommand;

pub const COMMAND_BAR_HEIGHT_PX: f32 = 36.;
pub const COMMAND_BAR_CHIP_MAX_WIDTH_PX: f32 = 168.;
const COMMAND_BAR_CHIP_MIN_WIDTH_PX: f32 = 48.;
const COMMAND_BAR_TRAILING_FIT_MIN_PX: f32 = 86.;
pub const COMMAND_BAR_CHIP_GAP_PX: f32 = 4.;
const COMMAND_BAR_SAFETY_MARGIN_PX: f32 = 6.;
/// 8 rows × 30px + 7 gaps × 2px + 8px vertical padding = 262px exact row boundary.
pub const COMMAND_BAR_POPUP_LIST_MAX_HEIGHT_PX: f32 = 262.;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CommandBarLayoutPlan {
    pub visible_count: usize,
    /// Optional width cap applied to the last visible chip when it is squeezed
    /// into the remaining trailing space rather than leaving a wide gap.
    pub trailing_max_width: Option<f32>,
}

/// Estimates the rendered pixel width of a single command chip on the Command Bar.
pub fn estimate_command_bar_chip_width(command: &QuickCommand) -> f32 {
    // px_2 (16px) + icon slot (14px) + gap (5px) = 35px base chrome.
    let fixed = 35.0;
    let text_width: f32 = command
        .label
        .chars()
        .map(|ch| match ch {
            ' ' => 3.6,
            'i' | 'l' | '1' | '.' | ',' | ':' | ';' | '/' | '-' | '_' | '|' | 'I' => 4.6,
            ch if ch.is_ascii() => 6.2,
            _ => 11.0,
        })
        .sum();
    (fixed + text_width.max(18.0))
        .clamp(COMMAND_BAR_CHIP_MIN_WIDTH_PX, COMMAND_BAR_CHIP_MAX_WIDTH_PX)
}

/// Computes how many leading commands fit on the single-line Command Bar for
/// `available_width_px`, capping the trailing chip when enough space remains to
/// show a meaningful truncated label instead of leaving an empty gap.
pub fn plan_command_bar_layout(
    commands: &[&QuickCommand],
    available_width_px: f32,
) -> CommandBarLayoutPlan {
    if commands.is_empty() || !available_width_px.is_finite() || available_width_px <= 0.0 {
        return CommandBarLayoutPlan {
            visible_count: 0,
            trailing_max_width: None,
        };
    }
    let budget = (available_width_px - COMMAND_BAR_SAFETY_MARGIN_PX).max(0.0);
    let mut used = 0.0_f32;
    let mut count = 0_usize;
    for command in commands {
        let chip_width = estimate_command_bar_chip_width(command);
        let needed = if count == 0 {
            chip_width
        } else {
            COMMAND_BAR_CHIP_GAP_PX + chip_width
        };
        if used + needed <= budget {
            used += needed;
            count += 1;
        } else {
            let remaining = if count == 0 {
                budget
            } else {
                budget - used - COMMAND_BAR_CHIP_GAP_PX
            };
            if remaining >= COMMAND_BAR_TRAILING_FIT_MIN_PX {
                return CommandBarLayoutPlan {
                    visible_count: count + 1,
                    trailing_max_width: Some(remaining.min(COMMAND_BAR_CHIP_MAX_WIDTH_PX)),
                };
            }
            break;
        }
    }
    if count == 0 && available_width_px >= 64.0 {
        CommandBarLayoutPlan {
            visible_count: 1,
            trailing_max_width: Some(budget.max(COMMAND_BAR_CHIP_MIN_WIDTH_PX)),
        }
    } else {
        CommandBarLayoutPlan {
            visible_count: count,
            trailing_max_width: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use nyaterm_core::QuickCommand;

    use super::{estimate_command_bar_chip_width, plan_command_bar_layout};

    fn sample_command(id: &str, label: &str, pinned: bool) -> QuickCommand {
        QuickCommand {
            id: id.to_string(),
            label: label.to_string(),
            command: "uptime".to_string(),
            shortcut: None,
            category_id: None,
            description: None,
            color_tag: None,
            icon_tag: None,
            pinned: pinned.then_some(true),
            execution_mode: None,
            segmented_send: None,
            raw_send: None,
            normalize_newlines: None,
            source: None,
            risk_level: None,
            updated_at: None,
            created_at: None,
            use_count: None,
            sort_order: None,
            extra: Default::default(),
        }
    }

    #[test]
    fn command_bar_plan_fits_exact_chips_and_squeezes_trailing_chip_when_space_permits() {
        let commands: Vec<QuickCommand> = (0..10)
            .map(|index| {
                sample_command(
                    &format!("c-{index}"),
                    &format!("查看集群节点状态-{index}"),
                    index < 2,
                )
            })
            .collect();

        let commands = commands.iter().collect::<Vec<_>>();
        assert_eq!(plan_command_bar_layout(&[], 500.0).visible_count, 0);
        assert_eq!(plan_command_bar_layout(&commands, 0.0).visible_count, 0);

        let w0 = estimate_command_bar_chip_width(commands[0]);
        let w1 = estimate_command_bar_chip_width(commands[1]);
        let w2 = estimate_command_bar_chip_width(commands[2]);

        // Exact budget for 3 full chips + small remainder (< 86px): keeps 3 without trailing cap.
        let exact_three = w0 + 4.0 + w1 + 4.0 + w2 + 20.0;
        let plan_three = plan_command_bar_layout(&commands, exact_three);
        assert_eq!(plan_three.visible_count, 3);
        assert!(plan_three.trailing_max_width.is_none());

        // Budget with ~100px left after 3 chips (< full w3, >= 86px): fits a 4th capped chip
        // instead of leaving a 100px blank gap before `» N`.
        let with_trailing = w0 + 4.0 + w1 + 4.0 + w2 + 4.0 + 100.0 + 6.0;
        let plan_four = plan_command_bar_layout(&commands, with_trailing);
        assert_eq!(plan_four.visible_count, 4);
        assert_eq!(plan_four.trailing_max_width, Some(100.0));

        // Large width fits all 10 with zero overflow.
        let plan_all = plan_command_bar_layout(&commands, 2400.0);
        assert_eq!(plan_all.visible_count, 10);
        assert!(plan_all.trailing_max_width.is_none());
    }

    #[test]
    fn command_bar_plan_keeps_one_truncated_chip_in_narrow_non_zero_strip() {
        let long = [
            sample_command("long-1", "列出全部工作负载与容器镜像仓库标签详情", true),
            sample_command("long-2", "扫描默认网关", false),
        ];
        let plan = plan_command_bar_layout(&[&long[0], &long[1]], 96.0);
        assert_eq!(plan.visible_count, 1);
        assert!(plan.trailing_max_width.is_some());
    }
}
