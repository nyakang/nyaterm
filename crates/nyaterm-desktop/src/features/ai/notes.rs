use super::state::references::note_query;
use crate::features::NyaTermApp;
use gpui::Context;

impl NyaTermApp {
    pub(super) fn note_folder_path<'a>(&'a self, mut parent: Option<&'a str>) -> String {
        let folders = self.notes.folders();
        let mut path = vec![];
        for _ in 0..folders.len() {
            let Some(folder) = folders.iter().find(|f| Some(f.id.as_str()) == parent) else {
                break;
            };
            path.push(folder.name.as_str());
            parent = folder.parent_id.as_deref();
        }
        path.reverse();
        path.join(" / ")
    }

    pub(super) fn note_candidates(&self) -> Vec<(String, String, String)> {
        let Some((_, query)) = self.ai.note_picker() else {
            return vec![];
        };
        let query = query.to_lowercase();
        self.notes
            .notes()
            .iter()
            .filter_map(|doc| {
                let path = self.note_folder_path(doc.parent_id.as_deref());
                (doc.title.to_lowercase().contains(&query) || path.to_lowercase().contains(&query))
                    .then(|| (doc.id.clone(), doc.title.clone(), path))
            })
            .collect()
    }

    pub(super) fn sync_note_picker(&mut self, text: &str, cx: &mut Context<Self>) {
        if text == self.ai.chat_prompt_draft() {
            return;
        }
        self.ai.move_note_picker(Some(0));
        if note_query(text).is_some()
            && self.ai.chat_agent_kind() == nyaterm_core::AiAgentKind::Nyaterm
        {
            self.load_notes_if_needed(cx);
        }
    }
    pub(super) fn note_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if self.ai.note_picker().is_none() {
            return false;
        }
        let n = self.note_candidates().len();
        let index = self.ai.note_index();
        let next = match key {
            "escape" => None,
            "up" if n > 0 => Some((index + n - 1) % n),
            "down" if n > 0 => Some((index + 1) % n),
            "tab" => return self.pick_note(None, cx),
            _ => return false,
        };
        self.ai.move_note_picker(next);
        self.defer_ai_panel_snapshot_flush(cx);
        true
    }
    pub(in crate::features) fn pick_note(
        &mut self,
        id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((before, _)) = self.ai.note_picker() else {
            return false;
        };
        let candidates = self.note_candidates();
        let candidate = match id {
            Some(id) => candidates.iter().find(|(key, _, _)| key == id),
            None => candidates.get(self.ai.note_index()),
        };
        let Some((key, title, _)) = candidate else {
            return false;
        };
        let draft = before.to_string();
        self.ai.toggle_note_ref(key.clone(), title.clone());
        self.set_ai_prompt_draft(draft, cx);
        true
    }
}
