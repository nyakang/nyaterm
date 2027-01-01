#[cfg(not(target_os = "macos"))]
use super::binding::parse_chord;
use super::binding::{ShortcutBinding, ShortcutChord, normalize_key_name};
use super::registry::{
    FILE_EXPLORER_KEY_CONTEXT, MODAL_KEY_CONTEXT, SAVED_CONNECTIONS_KEY_CONTEXT,
    SCREEN_LOCKED_KEY_CONTEXT, SHORTCUT_REGISTRY, ShortcutDefinition, ShortcutId, ShortcutKind,
    ShortcutScope,
};
use gpui::{KeyContext, Keystroke};
use nyaterm_i18n::t;
use std::collections::HashMap;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShortcutDiagnosticKind {
    Invalid(String),
    Conflict(ShortcutId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutDiagnostic {
    pub id: ShortcutId,
    pub kind: ShortcutDiagnosticKind,
}

#[derive(Debug, Clone)]
pub(super) struct ResolvedShortcut {
    pub(super) definition: &'static ShortcutDefinition,
    pub binding: ShortcutBinding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutInvocation {
    pub id: ShortcutId,
    pub tab_index: Option<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct ResolvedKeymap {
    pub(super) shortcuts: Vec<ResolvedShortcut>,
    pub diagnostics: Vec<ShortcutDiagnostic>,
}

impl ResolvedKeymap {
    pub fn resolve(overrides: &HashMap<String, String>) -> Self {
        let mut resolved = Self::default();
        let mut accepted: Vec<(ShortcutId, ShortcutScope, ShortcutChord)> = Vec::new();
        // Older versions left the new Clear All chord free for custom shortcuts.
        // Resolve that default last so an upgrade cannot turn a user's key into a buffer clear.
        let clear_all = ShortcutId::TerminalClearAll;
        let deferred =
            (!overrides.contains_key(clear_all.as_str())).then(|| clear_all.definition());
        let definitions = SHORTCUT_REGISTRY
            .iter()
            .filter(|item| deferred.is_none() || item.id != clear_all)
            .chain(deferred);
        for definition in definitions {
            let binding = match overrides.get(definition.id.as_str()) {
                Some(raw) if raw.is_empty() => continue,
                Some(raw) => match ShortcutBinding::parse(raw) {
                    Ok(binding) => binding,
                    Err(error) => {
                        resolved.diagnostics.push(ShortcutDiagnostic {
                            id: definition.id,
                            kind: ShortcutDiagnosticKind::Invalid(error),
                        });
                        continue;
                    }
                },
                None => definition.default_binding(),
            };
            let candidate_chords = expanded_chords(definition, &binding);
            let conflict = shortcut_conflict(definition.scope, &candidate_chords, &accepted);
            if let Some(first) = conflict {
                resolved.diagnostics.push(ShortcutDiagnostic {
                    id: definition.id,
                    kind: ShortcutDiagnosticKind::Conflict(first),
                });
                continue;
            }
            accepted.extend(
                candidate_chords
                    .into_iter()
                    .map(|chord| (definition.id, definition.scope, chord)),
            );
            resolved.shortcuts.push(ResolvedShortcut {
                definition,
                binding,
            });
        }
        // Preserve local copy on Windows/Linux after copy customization, but
        // yield to accepted bindings that can actually run in the terminal.
        // Resolve this last so the fallback does not displace user bindings.
        #[cfg(not(target_os = "macos"))]
        if !overrides
            .get(ShortcutId::TerminalCopy.as_str())
            .is_some_and(String::is_empty)
        {
            let chord = parse_chord("ctrl+insert").expect("copy fallback must be valid");
            if shortcut_conflict(
                ShortcutScope::Terminal,
                std::slice::from_ref(&chord),
                &accepted,
            )
            .is_none()
            {
                if let Some(copy) = resolved
                    .shortcuts
                    .iter_mut()
                    .find(|shortcut| shortcut.definition.id == ShortcutId::TerminalCopy)
                {
                    copy.binding.chords.push(chord);
                } else {
                    // An invalid/rejected copy override still keeps the existing
                    // local fallback; retain its diagnostic and discard its chords.
                    resolved.shortcuts.push(ResolvedShortcut {
                        definition: ShortcutId::TerminalCopy.definition(),
                        binding: ShortcutBinding {
                            chords: vec![chord],
                        },
                    });
                }
            }
        }
        resolved
    }

    pub fn uses_default(&self, id: ShortcutId) -> bool {
        self.shortcuts.iter().any(|shortcut| {
            shortcut.definition.id == id
                && shortcut.binding == shortcut.definition.default_binding()
        })
    }

    /// Only workspace-wide shortcuts may be intercepted by native child views.
    pub fn workspace_chords(&self) -> impl Iterator<Item = (Keystroke, ShortcutInvocation)> + '_ {
        self.shortcuts
            .iter()
            .filter(|shortcut| {
                matches!(
                    shortcut.definition.scope,
                    ShortcutScope::Global | ShortcutScope::Workspace
                )
            })
            .flat_map(|shortcut| {
                let definition = shortcut.definition;
                expanded_chords(definition, &shortcut.binding)
                    .into_iter()
                    .filter_map(move |chord| {
                        let tab_index = match definition.kind {
                            ShortcutKind::Direct => None,
                            ShortcutKind::IndexedTab { .. } => {
                                Some(chord.keystroke().key.parse().ok()?)
                            }
                        };
                        Some((
                            chord.into_keystroke(),
                            ShortcutInvocation {
                                id: definition.id,
                                tab_index,
                            },
                        ))
                    })
            })
    }

    pub fn diagnostic(&self, id: ShortcutId) -> Option<&ShortcutDiagnosticKind> {
        self.diagnostics
            .iter()
            .find(|diagnostic| diagnostic.id == id)
            .map(|diagnostic| &diagnostic.kind)
    }
}

fn shortcut_conflict(
    scope: ShortcutScope,
    chords: &[ShortcutChord],
    accepted: &[(ShortcutId, ShortcutScope, ShortcutChord)],
) -> Option<ShortcutId> {
    chords.iter().find_map(|chord| {
        accepted
            .iter()
            .find(|(_, accepted_scope, accepted_chord)| {
                scope.overlaps(*accepted_scope) && chord == accepted_chord
            })
            .map(|(id, _, _)| *id)
    })
}

pub fn resolve_invocation(
    resolved: &ResolvedKeymap,
    keystroke: &Keystroke,
    context_stack: &[KeyContext],
) -> Option<ShortcutInvocation> {
    let key = normalize_key_name(&keystroke.key);
    for shortcut in &resolved.shortcuts {
        let definition = shortcut.definition;
        if !scope_allows(definition.scope, context_stack) {
            continue;
        }
        match definition.kind {
            ShortcutKind::Direct => {
                if shortcut.binding.chords().iter().any(|chord| {
                    keystroke.modifiers == chord.keystroke().modifiers
                        && key == chord.keystroke().key
                        && !(definition.preserves_remote_input(chord)
                            && context_stack
                                .iter()
                                .any(|context| context.contains("RemoteDesktop")))
                }) {
                    return Some(ShortcutInvocation {
                        id: shortcut.definition.id,
                        tab_index: None,
                    });
                }
            }
            ShortcutKind::IndexedTab { first, last } => {
                // Indexed bindings substitute exactly one digit (1..=9).
                if let [digit @ b'0'..=b'9'] = key.as_bytes() {
                    let index = *digit - b'0';
                    if (first..=last).contains(&index)
                        && shortcut
                            .binding
                            .chords()
                            .iter()
                            .any(|template| template.keystroke().modifiers == keystroke.modifiers)
                    {
                        return Some(ShortcutInvocation {
                            id: definition.id,
                            tab_index: Some(usize::from(index)),
                        });
                    }
                }
            }
        }
    }
    None
}
pub(super) fn scope_allows(scope: ShortcutScope, context_stack: &[KeyContext]) -> bool {
    let has_context = |name: &str| context_stack.iter().any(|context| context.contains(name));
    if has_context("Dialog")
        || has_context(MODAL_KEY_CONTEXT)
        || has_context(SCREEN_LOCKED_KEY_CONTEXT)
    {
        return false;
    }
    match scope {
        ShortcutScope::Global | ShortcutScope::Workspace => true,
        // Search fields inherit Terminal from their parent surface, but must
        // keep their own editing shortcuts in both dispatch paths.
        ShortcutScope::Terminal => has_context("Terminal") && !has_context("Input"),
        ShortcutScope::TextInput => has_context("Input"),
        ShortcutScope::FileExplorer => has_context(FILE_EXPLORER_KEY_CONTEXT),
        ShortcutScope::SavedConnections => has_context(SAVED_CONNECTIONS_KEY_CONTEXT),
        ShortcutScope::Modal => has_context(MODAL_KEY_CONTEXT),
    }
}
pub fn shortcut_keys_for(id: &str, overrides: &HashMap<String, String>) -> Option<String> {
    let id = ShortcutId::parse(id)?;
    // Copy labels include the same fallback used by both dispatch paths.
    // Preserve the raw override when it needs a validation diagnostic.
    if id == ShortcutId::TerminalCopy {
        let resolved = ResolvedKeymap::resolve(overrides);
        if resolved.diagnostic(id).is_none()
            && let Some(shortcut) = resolved
                .shortcuts
                .iter()
                .find(|shortcut| shortcut.definition.id == id)
        {
            return Some(shortcut.binding.canonical());
        }
    }
    if let Some(raw) = overrides.get(id.as_str()) {
        return Some(raw.clone());
    }
    SHORTCUT_REGISTRY
        .iter()
        .find(|definition| definition.id == id)
        .map(ShortcutDefinition::default_keys)
}
pub fn append_shortcut_binding(
    id: ShortcutId,
    addition: &ShortcutBinding,
    overrides: &HashMap<String, String>,
) -> Result<Option<ShortcutBinding>, String> {
    let mut binding = match overrides.get(id.as_str()) {
        Some(raw) if raw.is_empty() => ShortcutBinding { chords: Vec::new() },
        Some(raw) => ShortcutBinding::parse(raw)?,
        None => id.definition().default_binding(),
    };
    // 复制的运行时备用键参与去重，持久化以已配置的组合为基础。
    let effective_copy = if id == ShortcutId::TerminalCopy {
        shortcut_keys_for(id.as_str(), overrides)
            .and_then(|keys| ShortcutBinding::parse(&keys).ok())
    } else {
        None
    };
    let previous_count = binding.chords().len();
    for chord in addition.chords() {
        if !binding.contains(chord)
            && !effective_copy
                .as_ref()
                .is_some_and(|copy| copy.contains(chord))
        {
            binding.chords.push(chord.clone());
        }
    }
    Ok((binding.chords().len() > previous_count).then_some(binding))
}

pub fn reset_known_overrides(overrides: &mut HashMap<String, String>) {
    overrides.retain(|id, _| ShortcutId::parse(id).is_none());
}
pub fn conflicting_shortcut(
    pending: &ShortcutBinding,
    exclude: ShortcutId,
    overrides: &HashMap<String, String>,
) -> Option<ShortcutId> {
    let pending_definition = SHORTCUT_REGISTRY.iter().find(|item| item.id == exclude)?;
    let pending_scope = pending_definition.scope;
    let pending_chords = expanded_chords(pending_definition, pending);
    for definition in SHORTCUT_REGISTRY {
        if definition.id == exclude || !pending_scope.overlaps(definition.scope) {
            continue;
        }
        let existing = match overrides.get(definition.id.as_str()) {
            Some(raw) => ShortcutBinding::parse(raw).ok(),
            None => Some(definition.default_binding()),
        };
        let Some(existing) = existing else {
            continue;
        };
        let existing_chords = expanded_chords(&definition, &existing);
        if pending_chords
            .iter()
            .any(|chord| existing_chords.contains(chord))
        {
            return Some(definition.id);
        }
    }
    None
}
fn expanded_chords(
    definition: &ShortcutDefinition,
    binding: &ShortcutBinding,
) -> Vec<ShortcutChord> {
    match definition.kind {
        ShortcutKind::Direct => binding.chords().to_vec(),
        ShortcutKind::IndexedTab { first, last } => binding
            .chords()
            .iter()
            .flat_map(|template| {
                (first..=last).map(move |index| template.with_key(index.to_string()))
            })
            .collect(),
    }
}

use nyaterm_core::{QuickCommand, terminal_macro::MacroCatalog};
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandShortcutTarget {
    QuickCommand(String),
    TerminalMacro(String),
}
#[derive(Debug, Clone)]
struct CommandShortcutEntry {
    target: CommandShortcutTarget,
    binding: ShortcutBinding,
}
#[derive(Debug, Default)]
pub struct CommandShortcutRegistry {
    entries: Vec<CommandShortcutEntry>,
    disabled_count: usize,
}
fn command_shortcut_builtin_conflict(
    binding: &ShortcutBinding,
    keymap: &ResolvedKeymap,
) -> Option<ShortcutId> {
    keymap.shortcuts.iter().find_map(|shortcut| {
        let definition = shortcut.definition;
        (definition.scope.overlaps(ShortcutScope::Terminal)
            && expanded_chords(definition, &shortcut.binding)
                .iter()
                .any(|chord| binding.contains(chord)))
        .then_some(shortcut.definition.id)
    })
}
pub fn validate_command_shortcut(
    raw: &str,
    target: &CommandShortcutTarget,
    commands: &[QuickCommand],
    macros: &MacroCatalog,
    overrides: &HashMap<String, String>,
) -> Result<ShortcutBinding, String> {
    let binding =
        ShortcutBinding::parse(raw).map_err(|_| t!("settings.keybindingsInvalid").into_owned())?;
    if let Some(conflict) =
        command_shortcut_builtin_conflict(&binding, &ResolvedKeymap::resolve(overrides))
    {
        return Err(t!(
            "settings.shortcutConflictMessage",
            shortcut = t!(conflict.definition().label_key)
        )
        .into_owned());
    }
    for command in commands {
        let other = CommandShortcutTarget::QuickCommand(command.id.clone());
        if &other != target
            && command
                .shortcut
                .as_deref()
                .and_then(|v| ShortcutBinding::parse(v).ok())
                .is_some_and(|v| binding.chords().iter().any(|c| v.chords().contains(c)))
        {
            return Err(t!("settings.keybindingsConflict", name = &command.label).into_owned());
        }
    }
    for document in &macros.macros {
        if document.version == 2 {
            continue;
        }
        let other = CommandShortcutTarget::TerminalMacro(document.id.clone());
        if &other != target
            && document
                .shortcut
                .as_deref()
                .and_then(|v| ShortcutBinding::parse(v).ok())
                .is_some_and(|v| binding.chords().iter().any(|c| v.chords().contains(c)))
        {
            return Err(t!("settings.keybindingsConflict", name = &document.name).into_owned());
        }
    }
    Ok(binding)
}
impl CommandShortcutRegistry {
    pub fn rebuild(
        &mut self,
        commands: &[QuickCommand],
        macros: &MacroCatalog,
        overrides: &HashMap<String, String>,
    ) {
        let keymap = ResolvedKeymap::resolve(overrides);
        let mut candidates = Vec::new();
        let mut disabled_count = 0;
        for c in commands {
            if let Some(raw) = c.shortcut.as_deref().filter(|v| !v.trim().is_empty()) {
                match ShortcutBinding::parse(raw) {
                    Ok(b) => {
                        candidates.push((CommandShortcutTarget::QuickCommand(c.id.clone()), b))
                    }
                    Err(_) => disabled_count += 1,
                }
            }
        }
        for m in &macros.macros {
            if m.version == 2 {
                continue;
            }
            if let Some(raw) = m.shortcut.as_deref().filter(|v| !v.trim().is_empty()) {
                match ShortcutBinding::parse(raw) {
                    Ok(b) => {
                        candidates.push((CommandShortcutTarget::TerminalMacro(m.id.clone()), b))
                    }
                    Err(_) => disabled_count += 1,
                }
            }
        }
        self.entries = candidates
            .iter()
            .enumerate()
            .filter_map(|(i, (target, binding))| {
                let duplicate = candidates.iter().enumerate().any(|(j, (_, other))| {
                    i != j && binding.chords().iter().any(|c| other.chords().contains(c))
                });
                (!duplicate && command_shortcut_builtin_conflict(binding, &keymap).is_none()).then(
                    || CommandShortcutEntry {
                        target: target.clone(),
                        binding: binding.clone(),
                    },
                )
            })
            .collect();
        disabled_count += candidates.len().saturating_sub(self.entries.len());
        self.disabled_count = disabled_count;
    }
    pub fn disabled_count(&self) -> usize {
        self.disabled_count
    }
    pub fn resolve(
        &self,
        keystroke: &Keystroke,
        contexts: &[KeyContext],
    ) -> Option<CommandShortcutTarget> {
        if !scope_allows(ShortcutScope::Terminal, contexts) {
            return None;
        }
        let key = normalize_key_name(&keystroke.key);
        self.entries.iter().find_map(|e| {
            e.binding
                .chords()
                .iter()
                .any(|c| keystroke.modifiers == c.keystroke().modifiers && key == c.keystroke().key)
                .then_some(e.target.clone())
        })
    }
}
