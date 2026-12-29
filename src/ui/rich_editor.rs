use std::path::{Path, PathBuf};

use crate::storage::reference_images;
use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::text_edit::TextEditState;
use egui::{
    AsIdSalt, Color32, CornerRadius, FontFamily, FontId, Frame, Id, KeyboardShortcut, Margin,
    Modifiers, RichText, Sense, Stroke, StrokeKind, Ui,
};

use super::motion::{DURATION_MICRO, anim_bool};
use super::theme::{ThemeTokens, blend_color, color_with_alpha, semibold_family};
use super::widgets::{
    ButtonTone, StyledButton, claim_form_entry_focus, enhance_checkbox_focus,
    is_keyboard_focus_visible, paint_focus_ring_animated, register_focusable,
    set_keyboard_focus_visible,
};

/// Configuration for [`rich_text_editor`].
#[derive(Debug, Clone, Copy)]
pub struct RichEditorConfig<'a> {
    pub hint_text: &'a str,
    pub min_rows: usize,
    pub accessible_label: Option<&'a str>,
    /// When `true`, pressing plain `Enter` while the document is a single plain
    /// paragraph reports `submitted = true` instead of splitting into a new line.
    /// `Shift+Enter` or any block formatting (bullets, headings, etc.) switches
    /// seamlessly into multi-block rich editing.
    pub submit_on_singleline_enter: bool,
    /// When `true`, the first text block claims form-entry focus when requested.
    pub claim_entry_focus: bool,
    /// Accept pasted clipboard images as local reference attachments.
    pub reference_images: bool,
}

impl<'a> RichEditorConfig<'a> {
    pub fn new(hint_text: &'a str, min_rows: usize) -> Self {
        Self {
            hint_text,
            min_rows,
            accessible_label: None,
            submit_on_singleline_enter: false,
            claim_entry_focus: false,
            reference_images: false,
        }
    }

    pub fn with_accessible_label(mut self, label: &'a str) -> Self {
        self.accessible_label = Some(label);
        self
    }

    pub fn with_submit_on_singleline_enter(mut self, enabled: bool) -> Self {
        self.submit_on_singleline_enter = enabled;
        self
    }

    pub fn with_reference_images(mut self, enabled: bool) -> Self {
        self.reference_images = enabled;
        self
    }

    pub fn with_claim_entry_focus(mut self, enabled: bool) -> Self {
        self.claim_entry_focus = enabled;
        self
    }
}

/// Result returned by [`rich_text_editor`].
#[derive(Debug, Clone, Copy, Default)]
pub struct RichEditorResponse {
    pub changed: bool,
    pub submitted: bool,
}

/// Per-character inline formatting flags (1 byte per visible character).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InlineStyle {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
}

impl InlineStyle {
    pub fn is_plain(self) -> bool {
        !self.bold && !self.italic && !self.code
    }
}

/// Structural kind of a WYSIWYG rich-text block.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum BlockKind {
    #[default]
    Paragraph,
    Heading(u8),
    BulletItem,
    NumberedItem,
    CheckItem {
        checked: bool,
    },
    Quote,
    CodeBlock {
        lang: String,
    },
}

/// A single WYSIWYG block storing clean visible text (zero Markdown syntax
/// markers) plus 1-to-1 per-character inline styles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RichBlock {
    pub kind: BlockKind,
    pub text: String,
    pub styles: Vec<InlineStyle>,
}

impl RichBlock {
    pub fn empty(kind: BlockKind) -> Self {
        Self {
            kind,
            text: String::new(),
            styles: Vec::new(),
        }
    }

    pub fn plain(kind: BlockKind, text: impl Into<String>) -> Self {
        let text = text.into();
        let len = text.chars().count();
        Self {
            kind,
            text,
            styles: vec![InlineStyle::default(); len],
        }
    }

    pub fn char_len(&self) -> usize {
        self.styles.len()
    }

    /// Reconciles `self.styles` after `self.text` was edited from `before` to `self.text`,
    /// painting newly inserted characters with `typing_style`.
    pub fn sync_styles_after_edit(&mut self, before: &str, typing_style: InlineStyle) {
        let old_chars: Vec<char> = before.chars().collect();
        let new_chars: Vec<char> = self.text.chars().collect();

        // Ensure styles matches `before` length defensively.
        if self.styles.len() != old_chars.len() {
            self.styles.resize(old_chars.len(), InlineStyle::default());
        }

        let min_len = old_chars.len().min(new_chars.len());
        let mut prefix = 0;
        while prefix < min_len && old_chars[prefix] == new_chars[prefix] {
            prefix += 1;
        }

        let max_suffix = min_len - prefix;
        let mut suffix = 0;
        while suffix < max_suffix
            && old_chars[old_chars.len() - 1 - suffix] == new_chars[new_chars.len() - 1 - suffix]
        {
            suffix += 1;
        }

        let inserted_len = new_chars.len().saturating_sub(prefix + suffix);
        let suffix_start_old = old_chars.len() - suffix;

        let mut next_styles = Vec::with_capacity(new_chars.len());
        next_styles.extend_from_slice(&self.styles[..prefix]);
        next_styles.extend(std::iter::repeat_n(typing_style, inserted_len));
        next_styles.extend_from_slice(&self.styles[suffix_start_old..]);
        self.styles = next_styles;
    }

    /// Toggles bold, italic, or inline code across the character range `[start..end)`.
    pub fn toggle_inline_style(&mut self, start: usize, end: usize, kind: InlineToggle) {
        let len = self.styles.len();
        let lo = start.min(end).min(len);
        let hi = start.max(end).min(len);
        if lo >= hi {
            return;
        }
        let all_on = self.styles[lo..hi].iter().all(|s| kind.get(*s));
        let target = !all_on;
        for s in &mut self.styles[lo..hi] {
            kind.set(s, target);
        }
    }

    /// Checks Notion/Word-style Markdown shortcuts typed at the start of a Paragraph
    /// (e.g. `- `, `1. `, `[ ] `, `### `, `> `, ```` ``` ````). Returns the number of
    /// leading characters stripped if a block transformation occurred.
    pub fn try_apply_markdown_shortcut(&mut self) -> Option<usize> {
        if self.kind != BlockKind::Paragraph {
            return None;
        }
        let (new_kind, strip_chars) = if self.text.starts_with("- ") || self.text.starts_with("* ")
        {
            (BlockKind::BulletItem, 2)
        } else if self.text.starts_with("[ ] ") {
            (BlockKind::CheckItem { checked: false }, 4)
        } else if self.text.starts_with("[] ") {
            (BlockKind::CheckItem { checked: false }, 3)
        } else if self.text.starts_with("[x] ") || self.text.starts_with("[X] ") {
            (BlockKind::CheckItem { checked: true }, 4)
        } else if self.text.starts_with("### ") {
            (BlockKind::Heading(3), 4)
        } else if self.text.starts_with("## ") {
            (BlockKind::Heading(2), 3)
        } else if self.text.starts_with("# ") {
            (BlockKind::Heading(1), 2)
        } else if self.text.starts_with("> ") {
            (BlockKind::Quote, 2)
        } else if self.text.starts_with("1. ") {
            (BlockKind::NumberedItem, 3)
        } else if self.text.starts_with("``` ") || self.text.starts_with("```\n") {
            (
                BlockKind::CodeBlock {
                    lang: String::new(),
                },
                4,
            )
        } else {
            return None;
        };

        let strip_bytes = char_to_byte_idx(&self.text, strip_chars);
        self.text.drain(..strip_bytes);
        if strip_chars <= self.styles.len() {
            self.styles.drain(..strip_chars);
        } else {
            self.styles.clear();
        }
        if matches!(new_kind, BlockKind::CodeBlock { .. }) {
            for s in &mut self.styles {
                *s = InlineStyle::default();
            }
        }
        self.kind = new_kind;
        Some(strip_chars)
    }
}

/// Inline formatting toggle target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineToggle {
    Bold,
    Italic,
    Code,
}

impl InlineToggle {
    pub fn get(self, style: InlineStyle) -> bool {
        match self {
            Self::Bold => style.bold,
            Self::Italic => style.italic,
            Self::Code => style.code,
        }
    }

    pub fn set(self, style: &mut InlineStyle, value: bool) {
        match self {
            Self::Bold => style.bold = value,
            Self::Italic => style.italic = value,
            Self::Code => style.code = value,
        }
    }
}

/// Toolbar / shortcut formatting actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatAction {
    Bold,
    Italic,
    InlineCode,
    Heading,
    BulletList,
    NumberList,
    Checklist,
    Quote,
    CodeBlock,
}

/// Full structured WYSIWYG document backed by standard Markdown serialization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RichDoc {
    pub blocks: Vec<RichBlock>,
}

impl Default for RichDoc {
    fn default() -> Self {
        Self {
            blocks: vec![RichBlock::empty(BlockKind::Paragraph)],
        }
    }
}

impl RichDoc {
    /// Parses Markdown text into clean WYSIWYG blocks (stripping raw syntax markers
    /// into structured `BlockKind` and per-character `InlineStyle`s).
    pub fn from_markdown(md: &str) -> Self {
        if md.is_empty() {
            return Self::default();
        }

        let raw_lines: Vec<&str> = md.split('\n').collect();
        let mut blocks = Vec::new();
        let mut i = 0;

        while i < raw_lines.len() {
            let line = raw_lines[i];
            let trimmed = line.trim_start();

            // Fenced code block: ```lang ... ```
            if let Some(lang) = trimmed.strip_prefix("```") {
                let lang_str = lang.trim().to_string();
                i += 1;
                let mut code_lines = Vec::new();
                while i < raw_lines.len() && !raw_lines[i].trim_start().starts_with("```") {
                    code_lines.push(raw_lines[i]);
                    i += 1;
                }
                if i < raw_lines.len() {
                    i += 1; // consume closing ```
                }
                blocks.push(RichBlock::plain(
                    BlockKind::CodeBlock { lang: lang_str },
                    code_lines.join("\n"),
                ));
                continue;
            }

            if let Some((level, rest)) = parse_heading(trimmed) {
                let (text, styles) = parse_inline_markdown(rest);
                blocks.push(RichBlock {
                    kind: BlockKind::Heading(level.min(3) as u8),
                    text,
                    styles,
                });
            } else if let Some((checked, rest)) = parse_checklist(trimmed) {
                let (text, styles) = parse_inline_markdown(rest);
                blocks.push(RichBlock {
                    kind: BlockKind::CheckItem { checked },
                    text,
                    styles,
                });
            } else if let Some(rest) = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
            {
                let (text, styles) = parse_inline_markdown(rest);
                blocks.push(RichBlock {
                    kind: BlockKind::BulletItem,
                    text,
                    styles,
                });
            } else if let Some((_, rest)) = parse_numbered_list(trimmed) {
                let (text, styles) = parse_inline_markdown(rest);
                blocks.push(RichBlock {
                    kind: BlockKind::NumberedItem,
                    text,
                    styles,
                });
            } else if let Some(rest) = trimmed
                .strip_prefix("> ")
                .or_else(|| trimmed.strip_prefix('>'))
            {
                let (text, styles) = parse_inline_markdown(rest);
                blocks.push(RichBlock {
                    kind: BlockKind::Quote,
                    text,
                    styles,
                });
            } else {
                let (text, styles) = parse_inline_markdown(line);
                blocks.push(RichBlock {
                    kind: BlockKind::Paragraph,
                    text,
                    styles,
                });
            }

            i += 1;
        }

        if blocks.is_empty() {
            blocks.push(RichBlock::empty(BlockKind::Paragraph));
        }

        Self { blocks }
    }

    /// Serializes the WYSIWYG document back into clean standard Markdown.
    pub fn to_markdown(&self) -> String {
        if self.blocks.len() == 1
            && self.blocks[0].kind == BlockKind::Paragraph
            && self.blocks[0].text.is_empty()
        {
            return String::new();
        }

        let mut out_lines: Vec<String> = Vec::with_capacity(self.blocks.len());
        let mut numbered_counter: usize = 0;

        for block in &self.blocks {
            if block.kind == BlockKind::NumberedItem {
                numbered_counter += 1;
            } else {
                numbered_counter = 0;
            }

            match &block.kind {
                BlockKind::Paragraph => {
                    out_lines.push(serialize_inline_markdown(&block.text, &block.styles));
                }
                BlockKind::Heading(level) => {
                    let hashes = "#".repeat((*level).clamp(1, 3) as usize);
                    let body = serialize_inline_markdown(&block.text, &block.styles);
                    out_lines.push(format!("{hashes} {body}"));
                }
                BlockKind::BulletItem => {
                    let body = serialize_inline_markdown(&block.text, &block.styles);
                    out_lines.push(format!("- {body}"));
                }
                BlockKind::NumberedItem => {
                    let body = serialize_inline_markdown(&block.text, &block.styles);
                    out_lines.push(format!("{numbered_counter}. {body}"));
                }
                BlockKind::CheckItem { checked } => {
                    let box_str = if *checked { "- [x] " } else { "- [ ] " };
                    let body = serialize_inline_markdown(&block.text, &block.styles);
                    out_lines.push(format!("{box_str}{body}"));
                }
                BlockKind::Quote => {
                    let body = serialize_inline_markdown(&block.text, &block.styles);
                    out_lines.push(format!("> {body}"));
                }
                BlockKind::CodeBlock { lang } => {
                    out_lines.push(format!("```{lang}\n{}\n```", block.text));
                }
            }
        }

        out_lines.join("\n")
    }

    /// Splits `blocks[block_idx]` at `char_idx` (called on Enter).
    /// Returns `(new_block_idx, new_caret_char_idx)`.
    pub fn split_block_on_enter(&mut self, block_idx: usize, char_idx: usize) -> (usize, usize) {
        let Some(block) = self.blocks.get_mut(block_idx) else {
            return (0, 0);
        };

        // Pressing Enter on an empty formatted block (list / checklist / quote / heading)
        // exits that block format back into a clean Paragraph (just like Word / Notion).
        if block.text.is_empty() && block.kind != BlockKind::Paragraph {
            block.kind = BlockKind::Paragraph;
            return (block_idx, 0);
        }

        let clamped = char_idx.min(block.char_len());
        let byte_idx = char_to_byte_idx(&block.text, clamped);
        let right_text = block.text.split_off(byte_idx);
        let right_styles = block.styles.split_off(clamped);

        let next_kind = match &block.kind {
            BlockKind::Paragraph | BlockKind::Heading(_) | BlockKind::CodeBlock { .. } => {
                BlockKind::Paragraph
            }
            BlockKind::BulletItem => BlockKind::BulletItem,
            BlockKind::NumberedItem => BlockKind::NumberedItem,
            BlockKind::CheckItem { .. } => BlockKind::CheckItem { checked: false },
            BlockKind::Quote => BlockKind::Quote,
        };

        self.blocks.insert(
            block_idx + 1,
            RichBlock {
                kind: next_kind,
                text: right_text,
                styles: right_styles,
            },
        );
        (block_idx + 1, 0)
    }

    /// Handles `Backspace` when the caret is collapsed at character index 0 of `block_idx`.
    /// Returns `Some((new_block_idx, new_caret_char_idx))` if handled.
    pub fn handle_backspace_at_start(&mut self, block_idx: usize) -> Option<(usize, usize)> {
        let block = self.blocks.get_mut(block_idx)?;

        // First, un-format a special block back to a plain Paragraph without losing text.
        if block.kind != BlockKind::Paragraph {
            block.kind = BlockKind::Paragraph;
            return Some((block_idx, 0));
        }

        if block_idx == 0 {
            return None;
        }

        // If previous block is a CodeBlock and current paragraph is empty, focus end of code block.
        if matches!(self.blocks[block_idx - 1].kind, BlockKind::CodeBlock { .. }) {
            let prev_end = self.blocks[block_idx - 1].char_len();
            if self.blocks[block_idx].text.is_empty() {
                self.blocks.remove(block_idx);
            }
            return Some((block_idx - 1, prev_end));
        }

        // Merge current paragraph into the end of the previous block.
        let removed = self.blocks.remove(block_idx);
        let prev = &mut self.blocks[block_idx - 1];
        let join_char_idx = prev.char_len();
        prev.text.push_str(&removed.text);
        prev.styles.extend(removed.styles);
        Some((block_idx - 1, join_char_idx))
    }

    /// Toggles the block kind of `blocks[block_idx]` between `target` and `Paragraph`.
    pub fn toggle_block_kind(&mut self, block_idx: usize, target: BlockKind) {
        let Some(block) = self.blocks.get_mut(block_idx) else {
            return;
        };
        if same_block_kind(&block.kind, &target) {
            block.kind = BlockKind::Paragraph;
        } else {
            if matches!(target, BlockKind::CodeBlock { .. }) {
                for s in &mut block.styles {
                    *s = InlineStyle::default();
                }
            }
            block.kind = target;
        }
    }

    /// Resets the document to a single empty plain paragraph.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Replaces the entire document with a single plain paragraph containing `text`
    /// styled uniformly with `style`.
    pub fn replace_all_with_text(&mut self, text: &str, style: InlineStyle) {
        let len = text.chars().count();
        self.blocks = vec![RichBlock {
            kind: BlockKind::Paragraph,
            text: text.to_string(),
            styles: vec![style; len],
        }];
    }

    /// Replaces the entire document by parsing pasted Markdown text.
    pub fn replace_all_with_markdown(&mut self, md: &str) {
        let normalized = md.replace("\r\n", "\n").replace('\r', "\n");
        *self = Self::from_markdown(&normalized);
    }

    /// Computes the effective inline style across the entire document (ignoring code blocks
    /// and empty blocks). A flag is `true` only when at least one non-code character exists
    /// and every such character has that flag enabled.
    pub fn effective_inline_style_all(&self) -> InlineStyle {
        let mut any_chars = false;
        let mut all_bold = true;
        let mut all_italic = true;
        let mut all_code = true;
        for block in &self.blocks {
            if matches!(block.kind, BlockKind::CodeBlock { .. }) {
                continue;
            }
            for &style in &block.styles {
                any_chars = true;
                all_bold &= style.bold;
                all_italic &= style.italic;
                all_code &= style.code;
            }
        }
        if any_chars {
            InlineStyle {
                bold: all_bold,
                italic: all_italic,
                code: all_code,
            }
        } else {
            InlineStyle::default()
        }
    }

    /// Toggles an inline style across every non-code block in the document.
    /// Returns the new target state (`true` = turned on, `false` = turned off).
    pub fn toggle_inline_style_all(&mut self, kind: InlineToggle) -> bool {
        let mut any_chars = false;
        let mut all_on = true;
        for block in &self.blocks {
            if matches!(block.kind, BlockKind::CodeBlock { .. }) {
                continue;
            }
            for &s in &block.styles {
                any_chars = true;
                if !kind.get(s) {
                    all_on = false;
                }
            }
        }
        let target = !any_chars || !all_on;
        for block in &mut self.blocks {
            if matches!(block.kind, BlockKind::CodeBlock { .. }) {
                continue;
            }
            for s in &mut block.styles {
                kind.set(s, target);
            }
        }
        target
    }

    /// Toggles the block kind across the entire document.
    /// If every block already matches `target`, all blocks revert to `Paragraph`;
    /// otherwise all blocks convert to `target` (merging into a single block for `CodeBlock`).
    pub fn toggle_block_kind_all(&mut self, target: BlockKind) {
        let all_same = !self.blocks.is_empty()
            && self
                .blocks
                .iter()
                .all(|b| same_block_kind(&b.kind, &target));
        if all_same {
            for block in &mut self.blocks {
                block.kind = BlockKind::Paragraph;
            }
            return;
        }

        if matches!(target, BlockKind::CodeBlock { .. }) {
            let combined = self
                .blocks
                .iter()
                .map(|b| b.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            self.blocks = vec![RichBlock::plain(target, combined)];
        } else {
            for block in &mut self.blocks {
                block.kind = target.clone();
            }
        }
    }

    pub fn is_single_plain_paragraph(&self) -> bool {
        self.blocks.len() == 1 && self.blocks[0].kind == BlockKind::Paragraph
    }

    pub fn is_completely_empty(&self) -> bool {
        self.blocks.len() == 1
            && self.blocks[0].kind == BlockKind::Paragraph
            && self.blocks[0].text.is_empty()
    }
}

/// Returns true when `text` spans multiple lines or starts with a Markdown block prefix.
pub fn is_multiline_or_block_markdown(text: &str) -> bool {
    if text.contains('\n') {
        return true;
    }
    let t = text.trim_start();
    t.starts_with("- ")
        || t.starts_with("* ")
        || t.starts_with("# ")
        || t.starts_with("## ")
        || t.starts_with("### ")
        || t.starts_with("#### ")
        || t.starts_with("> ")
        || t.starts_with("```")
        || parse_numbered_list(t).is_some()
}

#[derive(Clone, Default)]
struct RichEditorUiState {
    doc: RichDoc,
    last_synced_markdown: String,
    images: Vec<PathBuf>,
    image_error: Option<String>,
    active_block: usize,
    last_selection: Option<(usize, usize)>,
    /// True when the user pressed Cmd/Ctrl+A to select the entire multi-block document.
    all_selected: bool,
    typing_style: InlineStyle,
    /// When set, forces focus + cursor selection onto `(block_idx, start, end)` on the next paint.
    pending_focus: Option<(usize, usize, usize)>,
    /// Roving tabindex position (0..9) across the formatting toolbar (WAI-ARIA APG Toolbar pattern).
    toolbar_roving_idx: usize,
}

// The app supplies its actual storage directory, including --data-dir overrides.
pub fn set_reference_image_root(ctx: &egui::Context, root: &Path) {
    ctx.data_mut(|data| data.insert_temp(Id::NULL.with("shipdeck_image_root"), root.to_path_buf()));
}

fn image_root(ctx: &egui::Context) -> Option<PathBuf> {
    ctx.data(|data| data.get_temp(Id::NULL.with("shipdeck_image_root")))
}

// Attachments are serialized as trailing Markdown image references. Keeping them
// out of the text blocks avoids exposing raw paths or breaking text formatting.
fn split_image_references(text: &str, root: Option<&Path>) -> (String, Vec<PathBuf>) {
    let Some(root) = root else {
        return (text.to_owned(), Vec::new());
    };
    let mut lines = text.lines().collect::<Vec<_>>();
    let mut images = Vec::new();
    while let Some(line) = lines.last() {
        if let Some(path) = reference_images::parse_line(root, line) {
            images.push(path);
            lines.pop();
        } else {
            break;
        }
    }
    if images.is_empty() {
        return (text.to_owned(), images);
    }
    images.reverse();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    (lines.join("\n"), images)
}

fn markdown_with_images(doc: &RichDoc, images: &[PathBuf]) -> String {
    let mut md = doc.to_markdown();
    if !images.is_empty() {
        if !md.is_empty() {
            md.push_str("\n\n");
        }
        for (index, path) in images.iter().enumerate() {
            if index > 0 {
                md.push('\n');
            }
            md.push_str(&reference_images::markdown(path));
        }
    }
    md
}

fn image_texture(ui: &Ui, root: &Path, path: &Path) -> Option<egui::TextureHandle> {
    // Cache only small thumbnails and cap live textures, regardless of how many
    // tasks the user opens. File bytes stay in the reference-images folder.
    type TextureCache = Vec<(PathBuf, egui::TextureHandle)>;
    let cache_id = Id::NULL.with("shipdeck_image_textures");
    let mut cache: TextureCache = ui.ctx().data(|d| d.get_temp(cache_id)).unwrap_or_default();
    if let Some(i) = cache.iter().position(|(p, _)| p == path) {
        let entry = cache.remove(i);
        let texture = entry.1.clone();
        cache.push(entry);
        ui.ctx().data_mut(|d| d.insert_temp(cache_id, cache));
        return Some(texture);
    }
    let image = reference_images::thumbnail(root, path).ok()?;
    let texture = ui.ctx().load_texture(
        path.display().to_string(),
        image,
        egui::TextureOptions::LINEAR,
    );
    cache.push((path.to_owned(), texture.clone()));
    if cache.len() > 32 {
        drop(cache.remove(0));
    }
    ui.ctx().data_mut(|d| d.insert_temp(cache_id, cache));
    Some(texture)
}

fn render_image_preview(ui: &mut Ui, tokens: &ThemeTokens, root: &Path, path: &Path) {
    if let Some(texture) = image_texture(ui, root, path) {
        ui.add(
            egui::Image::new(&texture)
                .alt_text("Reference image")
                .max_width(ui.available_width().min(320.0))
                .max_height(180.0),
        )
        .on_hover_text(path.display().to_string());
    } else {
        ui.label(RichText::new("Reference image unavailable").color(tokens.accent_amber))
            .on_hover_text(path.display().to_string());
    }
}

/// Most recently used editor states kept in `ctx.data`. Browsing many missions, repos, or
/// playbooks creates one [`RichEditorUiState`] per editor id; without a cap every parsed
/// `RichDoc` stays pinned for the lifetime of the app.
const MAX_CACHED_RICH_EDITORS: usize = 8;

fn rich_editor_mru_id() -> Id {
    Id::unique("shipdeck_rich_editor_mru")
}

/// Moves `state_id` to the most-recent position of the editor MRU list and drops the
/// [`RichEditorUiState`] of any editor evicted past [`MAX_CACHED_RICH_EDITORS`].
///
/// Eviction is lossless for the document itself: an editor that renders again rebuilds its state
/// from its bound `text`, and caret/selection positions live in egui's `TextEditState`.
fn track_rich_editor_mru(ctx: &egui::Context, state_id: Id) {
    let mut evicted = Vec::new();
    ctx.data_mut(|d| {
        let mru = d.get_temp_mut_or_insert_with::<Vec<Id>>(rich_editor_mru_id(), Vec::new);
        if let Some(pos) = mru.iter().position(|id| *id == state_id) {
            mru.remove(pos);
        }
        mru.push(state_id);
        while mru.len() > MAX_CACHED_RICH_EDITORS {
            match mru.first().copied() {
                // Never evict the editor that was just touched (more editors than the cap in
                // one frame): drop the next-oldest entry instead so the list keeps shrinking.
                Some(oldest) if oldest == state_id => break,
                Some(oldest) => {
                    mru.remove(0);
                    evicted.push(oldest);
                }
                None => break,
            }
        }
    });
    for id in evicted {
        ctx.data_mut(|d| d.remove::<RichEditorUiState>(id));
    }
}

/// Renders an always-formatted WYSIWYG rich-text editor (like Word / Notion / Google Docs)
/// backed transparently by standard Markdown in `text`.
///
/// Users never see raw `**`, `*`, `` ` ``, `###`, or `- ` markers while typing — all
/// inline and block formatting renders live as you type, and serializes cleanly to Markdown.
pub fn rich_text_editor(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id_salt: impl AsIdSalt,
    text: &mut String,
    config: RichEditorConfig<'_>,
) -> RichEditorResponse {
    let base_id = ui.make_persistent_id(id_salt);
    let state_id = base_id.with("wysiwyg_state");

    let mut ui_state = ui
        .ctx()
        .data(|d| d.get_temp::<RichEditorUiState>(state_id))
        .unwrap_or_default();

    let image_root = if config.reference_images {
        image_root(ui.ctx())
    } else {
        None
    };

    // Sync from external changes (quick-add chips, repo switching, form reset, tests).
    if ui_state.last_synced_markdown != *text {
        let (body, images) = split_image_references(text, image_root.as_deref());
        ui_state.doc = RichDoc::from_markdown(&body);
        ui_state.images = images;
        ui_state.image_error = None;
        ui_state.last_synced_markdown = text.clone();
        ui_state.active_block = ui_state
            .active_block
            .min(ui_state.doc.blocks.len().saturating_sub(1));
        ui_state.last_selection = None;
        ui_state.all_selected = false;
    }

    // Detect which block (if any) currently owns keyboard focus.
    let mut focused_block: Option<usize> = None;
    for idx in 0..ui_state.doc.blocks.len() {
        let block_id = block_edit_id(base_id, idx);
        if ui.ctx().memory(|m| m.has_focus(block_id)) {
            focused_block = Some(idx);
            ui_state.active_block = idx;
            if let Some(te_state) = TextEditState::load(ui.ctx(), block_id)
                && let Some(range) = te_state.cursor.char_range()
            {
                let a: usize = range.primary.index.into();
                let b: usize = range.secondary.index.into();
                ui_state.last_selection = Some((a, b));
            }
            break;
        }
    }

    let is_focused = focused_block.is_some();
    let mut active_idx = ui_state
        .active_block
        .min(ui_state.doc.blocks.len().saturating_sub(1));

    let mut result = RichEditorResponse::default();
    let mut doc_mutated = false;
    let mut pending_action: Option<FormatAction> = None;
    let mut just_selected_all = false;
    let mut consumed_all_selection_edit = false;

    // Keyboard shortcuts while any block in this editor has focus.
    if is_focused {
        // egui-winit emits PasteImage for image clipboard contents with no text.
        // Consume it only in the focused requirements editor; normal text paste
        // remains entirely in egui's ordinary text editing path.
        if let Some(root) = image_root.as_deref() {
            let pasted = ui.input_mut(|input| {
                let mut images = Vec::new();
                input.events.retain(|event| {
                    if let egui::Event::PasteImage(image) = event {
                        images.push(image.clone());
                        false
                    } else {
                        true
                    }
                });
                images
            });
            for image in pasted {
                match reference_images::save(root, &image) {
                    Ok(path) => {
                        // Only replace the selection once the PNG is safely stored.
                        if ui_state.all_selected {
                            ui_state.doc.clear();
                            ui_state.images.clear();
                            ui_state.pending_focus = Some((0, 0, 0));
                        }
                        ui_state.images.push(path);
                        ui_state.image_error = None;
                        ui_state.all_selected = false;
                        doc_mutated = true;
                    }
                    Err(err) => ui_state.image_error = Some(err),
                }
                ui.ctx().request_repaint();
            }
        }

        // Cmd/Ctrl+A selects the entire multi-block document instead of just the focused line.
        let select_all_pressed = ui.input_mut(|i| {
            let mut matched = false;
            i.events.retain(|ev| {
                let is_select_all = matches!(
                    ev,
                    egui::Event::Key {
                        key: egui::Key::A,
                        pressed: true,
                        modifiers,
                        ..
                    } if modifiers.command_only()
                );
                if is_select_all {
                    matched = true;
                    false
                } else {
                    true
                }
            });
            matched
        });

        if select_all_pressed
            && (!ui_state.doc.is_completely_empty() || !ui_state.images.is_empty())
        {
            ui_state.all_selected = true;
            just_selected_all = true;
            ui_state.typing_style = ui_state.doc.effective_inline_style_all();
            let active_block_id = block_edit_id(base_id, active_idx);
            let active_len = ui_state.doc.blocks[active_idx].char_len();
            let mut te_state = TextEditState::load(ui.ctx(), active_block_id).unwrap_or_default();
            te_state.cursor.set_char_range(Some(CCursorRange::two(
                CCursor::new(0),
                CCursor::new(active_len),
            )));
            te_state.store(ui.ctx(), active_block_id);
            ui_state.last_selection = Some((active_len, 0));
            ui.ctx().request_repaint();
        }

        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, egui::Key::B)) {
            pending_action = Some(FormatAction::Bold);
        } else if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, egui::Key::I)) {
            pending_action = Some(FormatAction::Italic);
        } else if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, egui::Key::E)) {
            pending_action = Some(FormatAction::InlineCode);
        }

        // Handle whole-document copy / cut / paste / delete / replace / collapse when all blocks
        // are selected, before the focused single-block TextEdit can intercept those events.
        // Cutting and pasting a complete requirement into an empty editor
        // should restore its thumbnails, without treating ordinary text as Markdown.
        let restore_requirement = image_root.as_deref().is_some_and(|root| {
            ui_state.images.is_empty()
                && ui_state.doc.is_completely_empty()
                && ui.input(|i| {
                    i.events.iter().any(|event| {
                        matches!(event, egui::Event::Paste(text)
                            if text.lines().next_back().and_then(|line| reference_images::parse_line(root, line)).is_some())
                    })
                })
        });
        if (ui_state.all_selected || restore_requirement) && pending_action.is_none() {
            let submit_singleline_on_plain_enter =
                config.submit_on_singleline_enter && ui_state.doc.is_single_plain_paragraph();
            let commands = ui.input_mut(|i| {
                extract_whole_doc_commands(&mut i.events, submit_singleline_on_plain_enter)
            });
            for cmd in commands {
                match cmd {
                    WholeDocCommand::Copy => {
                        ui.ctx()
                            .copy_text(markdown_with_images(&ui_state.doc, &ui_state.images));
                    }
                    WholeDocCommand::Cut => {
                        ui.ctx()
                            .copy_text(markdown_with_images(&ui_state.doc, &ui_state.images));
                        ui_state.doc.clear();
                        ui_state.images.clear();
                        ui_state.all_selected = false;
                        ui_state.typing_style = InlineStyle::default();
                        ui_state.pending_focus = Some((0, 0, 0));
                        doc_mutated = true;
                        consumed_all_selection_edit = true;
                    }
                    WholeDocCommand::Paste(pasted) => {
                        if !pasted.is_empty() {
                            let (body, images) =
                                split_image_references(&pasted, image_root.as_deref());
                            ui_state.doc.replace_all_with_markdown(&body);
                            ui_state.images = images;
                            ui_state.all_selected = false;
                            ui_state.typing_style = InlineStyle::default();
                            let last_idx = ui_state.doc.blocks.len().saturating_sub(1);
                            let last_end = ui_state.doc.blocks[last_idx].char_len();
                            ui_state.pending_focus = Some((last_idx, last_end, last_end));
                            doc_mutated = true;
                            consumed_all_selection_edit = true;
                        }
                    }
                    WholeDocCommand::InsertText(inserted) => {
                        ui_state.images.clear();
                        ui_state
                            .doc
                            .replace_all_with_text(&inserted, ui_state.typing_style);
                        let _ = ui_state.doc.blocks[0].try_apply_markdown_shortcut();
                        let end = ui_state.doc.blocks[0].char_len();
                        ui_state.all_selected = false;
                        ui_state.pending_focus = Some((0, end, end));
                        doc_mutated = true;
                        consumed_all_selection_edit = true;
                    }
                    WholeDocCommand::Delete => {
                        ui_state.doc.clear();
                        ui_state.images.clear();
                        ui_state.all_selected = false;
                        ui_state.typing_style = InlineStyle::default();
                        ui_state.pending_focus = Some((0, 0, 0));
                        doc_mutated = true;
                        consumed_all_selection_edit = true;
                    }
                    WholeDocCommand::Enter { submit_singleline } => {
                        if submit_singleline {
                            result.submitted = true;
                        } else {
                            ui_state.doc.clear();
                            ui_state.images.clear();
                            ui_state.all_selected = false;
                            ui_state.typing_style = InlineStyle::default();
                            ui_state.pending_focus = Some((0, 0, 0));
                            doc_mutated = true;
                            consumed_all_selection_edit = true;
                        }
                    }
                    WholeDocCommand::CollapseStart => {
                        ui_state.all_selected = false;
                        ui_state.pending_focus = Some((0, 0, 0));
                        consumed_all_selection_edit = true;
                    }
                    WholeDocCommand::CollapseEnd => {
                        ui_state.all_selected = false;
                        let last_idx = ui_state.doc.blocks.len().saturating_sub(1);
                        let last_end = ui_state.doc.blocks[last_idx].char_len();
                        ui_state.pending_focus = Some((last_idx, last_end, last_end));
                        consumed_all_selection_edit = true;
                    }
                    WholeDocCommand::ClearForPreedit => {
                        ui_state.doc.clear();
                        ui_state.images.clear();
                        ui_state.all_selected = false;
                        ui_state.typing_style = InlineStyle::default();
                        ui_state.pending_focus = Some((0, 0, 0));
                        doc_mutated = true;
                        consumed_all_selection_edit = true;
                    }
                    WholeDocCommand::ClearSelectionOnly => {
                        ui_state.all_selected = false;
                    }
                }
            }
            active_idx = ui_state
                .active_block
                .min(ui_state.doc.blocks.len().saturating_sub(1));
            ui_state.active_block = active_idx;
        }
    }

    // Determine effective toolbar highlight state for the active block / selection.
    let active_block_kind: Option<BlockKind> = if ui_state.all_selected {
        let first = ui_state.doc.blocks.first().map(|b| &b.kind);
        if let Some(first_kind) = first
            && ui_state
                .doc
                .blocks
                .iter()
                .all(|b| same_block_kind(&b.kind, first_kind))
        {
            Some(first_kind.clone())
        } else {
            None
        }
    } else {
        Some(ui_state.doc.blocks[active_idx].kind.clone())
    };
    let effective_inline = if ui_state.all_selected {
        ui_state.doc.effective_inline_style_all()
    } else {
        effective_inline_style(
            &ui_state.doc.blocks[active_idx],
            ui_state.last_selection,
            ui_state.typing_style,
        )
    };

    let focus_t = anim_bool(
        ui.ctx(),
        base_id.with("rich_editor_focus"),
        is_focused,
        DURATION_MICRO,
    );
    let ring_focus_t = anim_bool(
        ui.ctx(),
        base_id.with("rich_editor_focus_ring"),
        is_focused && is_keyboard_focus_visible(ui.ctx()),
        DURATION_MICRO,
    );
    let border_color = blend_color(tokens.border_subtle, tokens.border_focus, focus_t);
    let border_width = 1.0 + 0.45 * focus_t;
    let toolbar_bg = if tokens.is_dark {
        Color32::from_rgb(0x13, 0x17, 0x20)
    } else {
        Color32::from_rgb(0xE9, 0xEC, 0xF4)
    };

    let frame_resp = Frame::new()
        .fill(tokens.bg_input)
        .stroke(Stroke::new(border_width, border_color))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::same(1))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;

            // Compact WYSIWYG formatting toolbar with active state indicators and WAI-ARIA APG
            // roving tabindex (1 single Tab stop across the entire toolbar; ArrowLeft/Right/Home/End
            // navigate between tools).
            let in_code_block = matches!(active_block_kind, Some(BlockKind::CodeBlock { .. }));
            let is_tool_enabled = |idx: usize| !in_code_block || idx >= 3;
            let mut roving_idx = ui_state.toolbar_roving_idx.min(8);
            if !is_tool_enabled(roving_idx) {
                roving_idx = 3;
            }
            let toolbar_focused_idx = (0..9)
                .find(|&i| ui.ctx().memory(|m| m.has_focus(toolbar_btn_id(base_id, i))));
            if let Some(cur) = toolbar_focused_idx {
                roving_idx = cur;
                let next_tool = ui.input_mut(|i| {
                    if i.consume_key(Modifiers::NONE, egui::Key::ArrowRight) {
                        Some(step_enabled_tool(cur, 1, is_tool_enabled))
                    } else if i.consume_key(Modifiers::NONE, egui::Key::ArrowLeft) {
                        Some(step_enabled_tool(cur, -1, is_tool_enabled))
                    } else if i.consume_key(Modifiers::NONE, egui::Key::Home) {
                        Some(if in_code_block { 3 } else { 0 })
                    } else if i.consume_key(Modifiers::NONE, egui::Key::End) {
                        Some(8)
                    } else {
                        None
                    }
                });
                if let Some(target) = next_tool
                    && target != cur
                {
                    roving_idx = target;
                    let target_id = toolbar_btn_id(base_id, target);
                    set_keyboard_focus_visible(ui.ctx(), true);
                    ui.memory_mut(|m| {
                        m.request_focus(target_id);
                        m.move_focus(egui::FocusDirection::None);
                    });
                    ui.ctx().request_repaint();
                }
            }
            ui_state.toolbar_roving_idx = roving_idx;

            Frame::new()
                .fill(toolbar_bg)
                .corner_radius(CornerRadius {
                    nw: 8,
                    ne: 8,
                    sw: 0,
                    se: 0,
                })
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().button_padding = egui::vec2(6.0, 3.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;

                        ui.add_enabled_ui(!in_code_block, |ui| {
                            if toolbar_btn(
                                ui,
                                tokens,
                                toolbar_btn_id(base_id, 0),
                                roving_idx == 0,
                                "B",
                                ToolbarGlyphStyle::Bold,
                                effective_inline.bold,
                                "Bold (Cmd/Ctrl+B)",
                            )
                            .clicked()
                            {
                                ui_state.toolbar_roving_idx = 0;
                                pending_action = Some(FormatAction::Bold);
                            }
                            if toolbar_btn(
                                ui,
                                tokens,
                                toolbar_btn_id(base_id, 1),
                                roving_idx == 1,
                                "I",
                                ToolbarGlyphStyle::Italic,
                                effective_inline.italic,
                                "Italic (Cmd/Ctrl+I)",
                            )
                            .clicked()
                            {
                                ui_state.toolbar_roving_idx = 1;
                                pending_action = Some(FormatAction::Italic);
                            }
                            if toolbar_btn(
                                ui,
                                tokens,
                                toolbar_btn_id(base_id, 2),
                                roving_idx == 2,
                                "</>",
                                ToolbarGlyphStyle::Mono,
                                effective_inline.code,
                                "Inline code (Cmd/Ctrl+E)",
                            )
                            .clicked()
                            {
                                ui_state.toolbar_roving_idx = 2;
                                pending_action = Some(FormatAction::InlineCode);
                            }
                        });

                        toolbar_sep(ui, tokens);

                        if toolbar_btn(
                            ui,
                            tokens,
                            toolbar_btn_id(base_id, 3),
                            roving_idx == 3,
                            "H",
                            ToolbarGlyphStyle::Bold,
                            matches!(active_block_kind, Some(BlockKind::Heading(_))),
                            "Heading",
                        )
                        .clicked()
                        {
                            ui_state.toolbar_roving_idx = 3;
                            pending_action = Some(FormatAction::Heading);
                        }
                        if toolbar_btn(
                            ui,
                            tokens,
                            toolbar_btn_id(base_id, 4),
                            roving_idx == 4,
                            "•",
                            ToolbarGlyphStyle::Regular,
                            active_block_kind == Some(BlockKind::BulletItem),
                            "Bullet list",
                        )
                        .clicked()
                        {
                            ui_state.toolbar_roving_idx = 4;
                            pending_action = Some(FormatAction::BulletList);
                        }
                        if toolbar_btn(
                            ui,
                            tokens,
                            toolbar_btn_id(base_id, 5),
                            roving_idx == 5,
                            "1.",
                            ToolbarGlyphStyle::Mono,
                            active_block_kind == Some(BlockKind::NumberedItem),
                            "Numbered list",
                        )
                        .clicked()
                        {
                            ui_state.toolbar_roving_idx = 5;
                            pending_action = Some(FormatAction::NumberList);
                        }
                        if toolbar_btn(
                            ui,
                            tokens,
                            toolbar_btn_id(base_id, 6),
                            roving_idx == 6,
                            "[ ]",
                            ToolbarGlyphStyle::Mono,
                            matches!(active_block_kind, Some(BlockKind::CheckItem { .. })),
                            "Checklist",
                        )
                        .clicked()
                        {
                            ui_state.toolbar_roving_idx = 6;
                            pending_action = Some(FormatAction::Checklist);
                        }
                        if toolbar_btn(
                            ui,
                            tokens,
                            toolbar_btn_id(base_id, 7),
                            roving_idx == 7,
                            ">",
                            ToolbarGlyphStyle::Mono,
                            active_block_kind == Some(BlockKind::Quote),
                            "Quote",
                        )
                        .clicked()
                        {
                            ui_state.toolbar_roving_idx = 7;
                            pending_action = Some(FormatAction::Quote);
                        }
                        if toolbar_btn(
                            ui,
                            tokens,
                            toolbar_btn_id(base_id, 8),
                            roving_idx == 8,
                            "{ }",
                            ToolbarGlyphStyle::Mono,
                            matches!(active_block_kind, Some(BlockKind::CodeBlock { .. })),
                            "Code block",
                        )
                        .clicked()
                        {
                            ui_state.toolbar_roving_idx = 8;
                            pending_action = Some(FormatAction::CodeBlock);
                        }
                    });
                });

            // Hairline divider flush between toolbar and document canvas
            let (div_rect, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter()
                .rect_filled(div_rect, CornerRadius::ZERO, tokens.border_subtle);

            // Apply toolbar / keyboard formatting action to the active block (or entire document
            // when all blocks are selected via Cmd/Ctrl+A).
            if let Some(action) = pending_action {
                let idx = ui_state
                    .active_block
                    .min(ui_state.doc.blocks.len().saturating_sub(1));

                if ui_state.all_selected {
                    match action {
                        FormatAction::Bold => {
                            let target = ui_state.doc.toggle_inline_style_all(InlineToggle::Bold);
                            ui_state.typing_style.bold = target;
                            doc_mutated = true;
                        }
                        FormatAction::Italic => {
                            let target = ui_state.doc.toggle_inline_style_all(InlineToggle::Italic);
                            ui_state.typing_style.italic = target;
                            doc_mutated = true;
                        }
                        FormatAction::InlineCode => {
                            let target = ui_state.doc.toggle_inline_style_all(InlineToggle::Code);
                            ui_state.typing_style.code = target;
                            doc_mutated = true;
                        }
                        FormatAction::Heading => {
                            ui_state.doc.toggle_block_kind_all(BlockKind::Heading(2));
                            doc_mutated = true;
                        }
                        FormatAction::BulletList => {
                            ui_state.doc.toggle_block_kind_all(BlockKind::BulletItem);
                            doc_mutated = true;
                        }
                        FormatAction::NumberList => {
                            ui_state.doc.toggle_block_kind_all(BlockKind::NumberedItem);
                            doc_mutated = true;
                        }
                        FormatAction::Checklist => {
                            ui_state
                                .doc
                                .toggle_block_kind_all(BlockKind::CheckItem { checked: false });
                            doc_mutated = true;
                        }
                        FormatAction::Quote => {
                            ui_state.doc.toggle_block_kind_all(BlockKind::Quote);
                            doc_mutated = true;
                        }
                        FormatAction::CodeBlock => {
                            ui_state.doc.toggle_block_kind_all(BlockKind::CodeBlock {
                                lang: String::new(),
                            });
                            doc_mutated = true;
                        }
                    }
                    let target_idx = idx.min(ui_state.doc.blocks.len().saturating_sub(1));
                    let target_len = ui_state.doc.blocks[target_idx].char_len();
                    ui_state.pending_focus = Some((target_idx, 0, target_len));
                } else {
                    let block_len = ui_state.doc.blocks[idx].char_len();
                    let (sel_a, sel_b) = ui_state
                        .last_selection
                        .map(|(a, b)| (a.min(block_len), b.min(block_len)))
                        .unwrap_or((block_len, block_len));

                    match action {
                        FormatAction::Bold => {
                            apply_inline_toggle_action(
                                &mut ui_state,
                                idx,
                                sel_a,
                                sel_b,
                                InlineToggle::Bold,
                                &mut doc_mutated,
                            );
                        }
                        FormatAction::Italic => {
                            apply_inline_toggle_action(
                                &mut ui_state,
                                idx,
                                sel_a,
                                sel_b,
                                InlineToggle::Italic,
                                &mut doc_mutated,
                            );
                        }
                        FormatAction::InlineCode => {
                            apply_inline_toggle_action(
                                &mut ui_state,
                                idx,
                                sel_a,
                                sel_b,
                                InlineToggle::Code,
                                &mut doc_mutated,
                            );
                        }
                        FormatAction::Heading => {
                            ui_state.doc.toggle_block_kind(idx, BlockKind::Heading(2));
                            ui_state.pending_focus = Some((idx, sel_a, sel_b));
                            doc_mutated = true;
                        }
                        FormatAction::BulletList => {
                            ui_state.doc.toggle_block_kind(idx, BlockKind::BulletItem);
                            ui_state.pending_focus = Some((idx, sel_a, sel_b));
                            doc_mutated = true;
                        }
                        FormatAction::NumberList => {
                            ui_state.doc.toggle_block_kind(idx, BlockKind::NumberedItem);
                            ui_state.pending_focus = Some((idx, sel_a, sel_b));
                            doc_mutated = true;
                        }
                        FormatAction::Checklist => {
                            ui_state
                                .doc
                                .toggle_block_kind(idx, BlockKind::CheckItem { checked: false });
                            ui_state.pending_focus = Some((idx, sel_a, sel_b));
                            doc_mutated = true;
                        }
                        FormatAction::Quote => {
                            ui_state.doc.toggle_block_kind(idx, BlockKind::Quote);
                            ui_state.pending_focus = Some((idx, sel_a, sel_b));
                            doc_mutated = true;
                        }
                        FormatAction::CodeBlock => {
                            ui_state.doc.toggle_block_kind(
                                idx,
                                BlockKind::CodeBlock {
                                    lang: String::new(),
                                },
                            );
                            ui_state.pending_focus = Some((idx, sel_a, sel_b));
                            doc_mutated = true;
                        }
                    }
                }
            }

            // Document canvas with comfortable uniform padding
            let min_body_h = (config.min_rows.max(2) as f32) * 17.5;
            Frame::new()
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 4.0;

                    let body_start_y = ui.cursor().top();
                    let mut post_op: Option<BlockPostOp> = None;
                    let mut numbered_counter: usize = 0;
                    let total_blocks = ui_state.doc.blocks.len();
                    let is_single_plain = ui_state.doc.is_single_plain_paragraph();
                    let show_root_hint = ui_state.doc.is_completely_empty();
                    let mut any_block_focused_after = false;
                    let mut clear_all_selected_after_loop = false;

                    for idx in 0..total_blocks {
                        let kind_snapshot = ui_state.doc.blocks[idx].kind.clone();
                        if kind_snapshot == BlockKind::NumberedItem {
                            numbered_counter += 1;
                        } else {
                            numbered_counter = 0;
                        }

                        let block_id = block_edit_id(base_id, idx);
                        let block_focused = ui.ctx().memory(|m| m.has_focus(block_id));
                        let in_code_block = matches!(kind_snapshot, BlockKind::CodeBlock { .. });

                        // Read current cursor before TextEdit consumes keys
                        let current_cursor = if block_focused {
                            TextEditState::load(ui.ctx(), block_id)
                                .and_then(|s| s.cursor.char_range())
                                .map(|r| {
                                    let a: usize = r.primary.index.into();
                                    let b: usize = r.secondary.index.into();
                                    (a, b)
                                })
                        } else {
                            None
                        };

                        // Intercept block-level keys BEFORE TextEdit processes them
                        if block_focused
                            && post_op.is_none()
                            && !ui_state.all_selected
                            && !consumed_all_selection_edit
                        {
                            let (cur_a, cur_b) = current_cursor
                                .unwrap_or((ui_state.doc.blocks[idx].char_len(), ui_state.doc.blocks[idx].char_len()));
                            let collapsed = cur_a == cur_b;

                            if !in_code_block {
                                let singleline_submit =
                                    config.submit_on_singleline_enter && is_single_plain;

                                // Check Shift+Enter with exact modifiers before plain Enter;
                                // egui's `consume_key(Modifiers::NONE, ...)` uses
                                // `matches_logically`, which ignores extra Shift/Alt modifiers
                                // and would otherwise swallow Shift+Enter as a plain submit.
                                if ui.input_mut(|i| {
                                    consume_exact_key(i, Modifiers::SHIFT, egui::Key::Enter)
                                }) {
                                    post_op =
                                        Some(BlockPostOp::SplitEnter(idx, cur_a.min(cur_b)));
                                } else if ui.input_mut(|i| {
                                    consume_exact_key(i, Modifiers::NONE, egui::Key::Enter)
                                }) {
                                    if singleline_submit {
                                        result.submitted = true;
                                    } else {
                                        post_op =
                                            Some(BlockPostOp::SplitEnter(idx, cur_a.min(cur_b)));
                                    }
                                }
                            }

                            if post_op.is_none()
                                && collapsed
                                && cur_a == 0
                                && (kind_snapshot != BlockKind::Paragraph || idx > 0)
                                && ui.input_mut(|i| {
                                    consume_exact_key(i, Modifiers::NONE, egui::Key::Backspace)
                                })
                            {
                                post_op = Some(BlockPostOp::BackspaceAtStart(idx));
                            }

                            if post_op.is_none()
                                && collapsed
                                && cur_a == 0
                                && idx > 0
                                && ui.input_mut(|i| {
                                    consume_exact_key(i, Modifiers::NONE, egui::Key::ArrowUp)
                                })
                            {
                                post_op = Some(BlockPostOp::FocusPrev(idx));
                            }

                            if post_op.is_none()
                                && collapsed
                                && cur_a >= ui_state.doc.blocks[idx].char_len()
                                && idx + 1 < total_blocks
                                && ui.input_mut(|i| {
                                    consume_exact_key(i, Modifiers::NONE, egui::Key::ArrowDown)
                                })
                            {
                                post_op = Some(BlockPostOp::FocusNext(idx));
                            }
                        }

                        // Sync typing_style from the character immediately left of the caret
                        // when moving the caret (unless user explicitly toggled a style at caret).
                        let before_text = ui_state.doc.blocks[idx].text.clone();
                        let block_hint: &str = if idx == 0 && show_root_hint {
                            config.hint_text
                        } else {
                            match &kind_snapshot {
                                BlockKind::Heading(_) => "Heading",
                                BlockKind::BulletItem => "List item",
                                BlockKind::NumberedItem => "List item",
                                BlockKind::CheckItem { .. } => "To-do",
                                BlockKind::Quote => "Quote",
                                BlockKind::CodeBlock { .. } => "Code...",
                                BlockKind::Paragraph => "",
                            }
                        };

                        let acc_label_owned: Option<String> = if idx == 0 {
                            config.accessible_label.map(str::to_string)
                        } else {
                            Some(match config.accessible_label {
                                Some(label) => format!("{label} (block {})", idx + 1),
                                None => format!("Rich text block {}", idx + 1),
                            })
                        };

                        let block_opts = BlockRenderOpts {
                            edit_id: block_id,
                            numbered_index: numbered_counter,
                            hint_text: block_hint,
                            accessible_label: acc_label_owned.as_deref(),
                            paint_unfocused_all_selection: ui_state.all_selected && !block_focused,
                        };

                        let (edit_resp, new_cursor, checkbox_toggled) = render_wysiwyg_block(
                            ui,
                            tokens,
                            &mut ui_state.doc.blocks[idx],
                            &block_opts,
                        );

                        if ui_state.all_selected
                            && total_blocks > 1
                            && ui_state.doc.blocks[idx].text.is_empty()
                        {
                            let h = edit_resp.rect.height().max(14.0);
                            let empty_sel_rect = egui::Rect::from_min_size(
                                edit_resp.rect.min,
                                egui::vec2(h * 0.5, h),
                            );
                            ui.painter().rect_filled(
                                empty_sel_rect,
                                CornerRadius::same(2),
                                ui.visuals().selection.bg_fill,
                            );
                        }

                        register_focusable(ui, &edit_resp);
                        if config.claim_entry_focus && idx == 0 {
                            claim_form_entry_focus(ui, &edit_resp);
                        }
                        if edit_resp.gained_focus() {
                            edit_resp.scroll_to_me(None);
                        }

                        if edit_resp.gained_focus() || edit_resp.has_focus() {
                            any_block_focused_after = true;
                        }

                        if checkbox_toggled {
                            doc_mutated = true;
                        }

                        if edit_resp.changed() {
                            ui_state.doc.blocks[idx]
                                .sync_styles_after_edit(&before_text, ui_state.typing_style);
                            if let Some(stripped) =
                                ui_state.doc.blocks[idx].try_apply_markdown_shortcut()
                            {
                                let next_pos = new_cursor
                                    .map(|(a, _)| a.saturating_sub(stripped))
                                    .unwrap_or(0);
                                post_op = Some(BlockPostOp::RefocusAt(idx, next_pos));
                            }
                            doc_mutated = true;
                            ui.ctx().request_repaint();
                        }

                        if ui_state.all_selected {
                            if checkbox_toggled
                                || edit_resp.clicked()
                                || edit_resp.drag_started()
                                || edit_resp.is_pointer_button_down_on()
                                || (edit_resp.gained_focus()
                                    && !just_selected_all
                                    && pending_action.is_none())
                            {
                                clear_all_selected_after_loop = true;
                            } else if edit_resp.has_focus()
                                && !just_selected_all
                                && pending_action.is_none()
                                && ui_state.pending_focus.is_none()
                            {
                                let block_len = ui_state.doc.blocks[idx].char_len();
                                let still_full_block = new_cursor
                                    .is_some_and(|(a, b)| a.min(b) == 0 && a.max(b) == block_len);
                                if !still_full_block || edit_resp.changed() {
                                    clear_all_selected_after_loop = true;
                                }
                            }
                        }

                        if edit_resp.gained_focus() || edit_resp.has_focus() {
                            ui_state.active_block = idx;
                            if let Some((a, b)) = new_cursor {
                                let moved = ui_state.last_selection != Some((a, b));
                                ui_state.last_selection = Some((a, b));
                                if moved && !edit_resp.changed() && !ui_state.all_selected {
                                    ui_state.typing_style = style_at_caret(
                                        &ui_state.doc.blocks[idx],
                                        a.min(b),
                                    );
                                }
                            }
                        }
                    }

                    if ui_state.all_selected
                        && (clear_all_selected_after_loop
                            || (!any_block_focused_after
                                && toolbar_focused_idx.is_none()
                                && ui_state.pending_focus.is_none()))
                    {
                        ui_state.all_selected = false;
                        ui.ctx().request_repaint();
                    }

                    // Apply deferred structural block operation (Enter / Backspace / Arrow nav)
                    if let Some(op) = post_op {
                        match op {
                            BlockPostOp::SplitEnter(idx, char_idx) => {
                                let (new_idx, new_pos) =
                                    ui_state.doc.split_block_on_enter(idx, char_idx);
                                ui_state.pending_focus = Some((new_idx, new_pos, new_pos));
                                doc_mutated = true;
                                ui.ctx().request_repaint();
                            }
                            BlockPostOp::BackspaceAtStart(idx) => {
                                if let Some((new_idx, new_pos)) =
                                    ui_state.doc.handle_backspace_at_start(idx)
                                {
                                    ui_state.pending_focus = Some((new_idx, new_pos, new_pos));
                                    doc_mutated = true;
                                    ui.ctx().request_repaint();
                                }
                            }
                            BlockPostOp::FocusPrev(idx) => {
                                let prev_idx = idx.saturating_sub(1);
                                let prev_end = ui_state.doc.blocks[prev_idx].char_len();
                                ui_state.pending_focus = Some((prev_idx, prev_end, prev_end));
                                ui.ctx().request_repaint();
                            }
                            BlockPostOp::FocusNext(idx) => {
                                let next_idx = (idx + 1).min(ui_state.doc.blocks.len() - 1);
                                ui_state.pending_focus = Some((next_idx, 0, 0));
                                ui.ctx().request_repaint();
                            }
                            BlockPostOp::RefocusAt(idx, pos) => {
                                ui_state.pending_focus = Some((idx, pos, pos));
                                ui.ctx().request_repaint();
                            }
                        }
                    }

                    if let Some(root) = image_root.as_deref() {
                        let mut removed = None;
                        for (index, path) in ui_state.images.iter().enumerate() {
                            ui.horizontal_top(|ui| {
                                render_image_preview(ui, tokens, root, path);
                                if ui.add(StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                    .accessible_label(format!("Remove reference image {}", index + 1)))
                                    .clicked()
                                {
                                    removed = Some(index);
                                }
                            });
                        }
                        if let Some(index) = removed {
                            ui_state.images.remove(index);
                            doc_mutated = true;
                        }
                        if !ui_state.images.is_empty() {
                            ui.label(RichText::new("Saved locally. Attach the images separately if your cloud agent can’t access these files.")
                                .size(11.0).color(tokens.text_muted));
                        }
                        if let Some(error) = &ui_state.image_error {
                            ui.label(RichText::new(error).color(tokens.accent_amber));
                        }
                    }

                    // Fill remaining min height with clickable canvas space that focuses the end
                    // of the last block (just like clicking empty paper in a .docx editor).
                    // Use Sense::CLICK (non-focusable) so keyboard Tab skips the empty filler rect.
                    let used_h = (ui.cursor().top() - body_start_y).max(0.0);
                    let remaining_h = (min_body_h - used_h).max(0.0);
                    if remaining_h > 2.0 {
                        let (_, filler_resp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), remaining_h),
                            Sense::CLICK,
                        );
                        if filler_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                        }
                        if filler_resp.clicked() {
                            let last_idx = ui_state.doc.blocks.len().saturating_sub(1);
                            let end = ui_state.doc.blocks[last_idx].char_len();
                            ui_state.all_selected = false;
                            ui_state.pending_focus = Some((last_idx, end, end));
                        }
                    }
                });
        });

    if ring_focus_t > 0.01 {
        paint_focus_ring_animated(
            ui,
            frame_resp.response.rect,
            CornerRadius::same(9),
            tokens,
            false,
            ring_focus_t,
        );
    }

    // Apply any pending focus/cursor transfer AFTER all TextEdits have rendered on this
    // frame so toolbar clicks (which trigger `clicked_elsewhere()` on the TextEdit) never
    // immediately surrender the freshly requested focus.
    if let Some((f_idx, f_start, f_end)) = ui_state.pending_focus.take() {
        let target_idx = f_idx.min(ui_state.doc.blocks.len().saturating_sub(1));
        let target_id = block_edit_id(base_id, target_idx);
        let target_len = ui_state.doc.blocks[target_idx].char_len();
        let clamped_start = f_start.min(target_len);
        let clamped_end = f_end.min(target_len);
        let mut te_state = TextEditState::load(ui.ctx(), target_id).unwrap_or_default();
        te_state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(clamped_start),
            CCursor::new(clamped_end),
        )));
        te_state.store(ui.ctx(), target_id);
        ui.memory_mut(|m| m.request_focus(target_id));
        ui_state.active_block = target_idx;
        ui_state.last_selection = Some((clamped_end, clamped_start));
        ui.ctx().request_repaint();
    }

    if doc_mutated {
        let md = markdown_with_images(&ui_state.doc, &ui_state.images);
        *text = md.clone();
        ui_state.last_synced_markdown = md;
        result.changed = true;
    }

    ui.ctx().data_mut(|d| d.insert_temp(state_id, ui_state));
    track_rich_editor_mru(ui.ctx(), state_id);

    result
}

enum BlockPostOp {
    SplitEnter(usize, usize),
    BackspaceAtStart(usize),
    FocusPrev(usize),
    FocusNext(usize),
    RefocusAt(usize, usize),
}

enum WholeDocCommand {
    Copy,
    Cut,
    Paste(String),
    InsertText(String),
    Delete,
    Enter { submit_singleline: bool },
    CollapseStart,
    CollapseEnd,
    ClearForPreedit,
    ClearSelectionOnly,
}

fn extract_whole_doc_commands(
    events: &mut Vec<egui::Event>,
    submit_singleline_on_plain_enter: bool,
) -> Vec<WholeDocCommand> {
    let old_events = std::mem::take(events);
    let mut kept = Vec::with_capacity(old_events.len());
    let mut commands = Vec::new();
    let mut still_all_selected = true;
    let mut absorb_text_after_clear = false;

    for ev in old_events {
        if !still_all_selected {
            if absorb_text_after_clear {
                match ev {
                    egui::Event::Text(s) if !s.is_empty() && s != "\n" && s != "\r" => {
                        if let Some(WholeDocCommand::InsertText(buf)) = commands.last_mut() {
                            buf.push_str(&s);
                        } else {
                            commands.push(WholeDocCommand::InsertText(s));
                        }
                        continue;
                    }
                    egui::Event::Ime(egui::ImeEvent::Commit(s)) if !s.is_empty() => {
                        if let Some(WholeDocCommand::InsertText(buf)) = commands.last_mut() {
                            buf.push_str(&s);
                        } else {
                            commands.push(WholeDocCommand::InsertText(s));
                        }
                        continue;
                    }
                    other => {
                        kept.push(other);
                        continue;
                    }
                }
            }
            kept.push(ev);
            continue;
        }

        match ev {
            egui::Event::Copy => {
                commands.push(WholeDocCommand::Copy);
            }
            egui::Event::Cut => {
                commands.push(WholeDocCommand::Cut);
                still_all_selected = false;
                absorb_text_after_clear = true;
            }
            egui::Event::Paste(text) => {
                commands.push(WholeDocCommand::Paste(text));
                still_all_selected = false;
            }
            egui::Event::Text(s) if !s.is_empty() && s != "\n" && s != "\r" => {
                commands.push(WholeDocCommand::InsertText(s));
                still_all_selected = false;
                absorb_text_after_clear = true;
            }
            egui::Event::Ime(egui::ImeEvent::Commit(s)) if !s.is_empty() => {
                commands.push(WholeDocCommand::InsertText(s));
                still_all_selected = false;
                absorb_text_after_clear = true;
            }
            egui::Event::Ime(egui::ImeEvent::Preedit {
                text,
                active_range_chars,
            }) if !text.is_empty() => {
                commands.push(WholeDocCommand::ClearForPreedit);
                still_all_selected = false;
                kept.push(egui::Event::Ime(egui::ImeEvent::Preedit {
                    text,
                    active_range_chars,
                }));
            }
            egui::Event::Key {
                key: egui::Key::Backspace | egui::Key::Delete,
                pressed: true,
                ..
            } => {
                commands.push(WholeDocCommand::Delete);
                still_all_selected = false;
                absorb_text_after_clear = true;
            }
            egui::Event::Key {
                key: egui::Key::Enter,
                pressed: true,
                modifiers,
                ..
            } if !modifiers.command => {
                let submit_singleline = submit_singleline_on_plain_enter && modifiers.is_none();
                commands.push(WholeDocCommand::Enter { submit_singleline });
                still_all_selected = false;
                absorb_text_after_clear = !submit_singleline;
            }
            egui::Event::Key {
                key: egui::Key::ArrowLeft | egui::Key::ArrowUp | egui::Key::Home,
                pressed: true,
                modifiers,
                ..
            } => {
                still_all_selected = false;
                if modifiers.shift {
                    commands.push(WholeDocCommand::ClearSelectionOnly);
                    kept.push(ev);
                } else {
                    commands.push(WholeDocCommand::CollapseStart);
                }
            }
            egui::Event::Key {
                key: egui::Key::ArrowRight | egui::Key::ArrowDown | egui::Key::End,
                pressed: true,
                modifiers,
                ..
            } => {
                still_all_selected = false;
                if modifiers.shift {
                    commands.push(WholeDocCommand::ClearSelectionOnly);
                    kept.push(ev);
                } else {
                    commands.push(WholeDocCommand::CollapseEnd);
                }
            }
            other => kept.push(other),
        }
    }

    *events = kept;
    commands
}

fn consume_exact_key(input: &mut egui::InputState, modifiers: Modifiers, key: egui::Key) -> bool {
    let mut matched = false;
    input.events.retain(|ev| {
        let is_match = matches!(
            ev,
            egui::Event::Key {
                key: ev_key,
                pressed: true,
                modifiers: ev_mods,
                ..
            } if *ev_key == key && ev_mods.matches_exact(modifiers)
        );
        if is_match {
            matched = true;
            false
        } else {
            true
        }
    });
    matched
}

fn same_block_kind(a: &BlockKind, b: &BlockKind) -> bool {
    matches!(
        (a, b),
        (BlockKind::Paragraph, BlockKind::Paragraph)
            | (BlockKind::Heading(_), BlockKind::Heading(_))
            | (BlockKind::BulletItem, BlockKind::BulletItem)
            | (BlockKind::NumberedItem, BlockKind::NumberedItem)
            | (BlockKind::CheckItem { .. }, BlockKind::CheckItem { .. })
            | (BlockKind::Quote, BlockKind::Quote)
            | (BlockKind::CodeBlock { .. }, BlockKind::CodeBlock { .. })
    )
}

struct BlockRenderOpts<'a> {
    edit_id: Id,
    numbered_index: usize,
    hint_text: &'a str,
    accessible_label: Option<&'a str>,
    paint_unfocused_all_selection: bool,
}

/// Transfer focus once when an inline editor replaces its Edit button.
pub(super) fn focus_first_block(ui: &Ui, id_salt: impl AsIdSalt) {
    let id = block_edit_id(ui.make_persistent_id(id_salt), 0);
    ui.memory_mut(|memory| memory.request_focus(id));
}

fn block_edit_id(base_id: Id, idx: usize) -> Id {
    base_id.with(("wysiwyg_block", idx))
}

fn apply_inline_toggle_action(
    ui_state: &mut RichEditorUiState,
    idx: usize,
    sel_a: usize,
    sel_b: usize,
    toggle: InlineToggle,
    doc_mutated: &mut bool,
) {
    if sel_a != sel_b {
        ui_state.doc.blocks[idx].toggle_inline_style(sel_a, sel_b, toggle);
        let lo = sel_a.min(sel_b);
        if let Some(&s) = ui_state.doc.blocks[idx].styles.get(lo) {
            ui_state.typing_style = s;
        }
        *doc_mutated = true;
    } else {
        let next = !toggle.get(ui_state.typing_style);
        toggle.set(&mut ui_state.typing_style, next);
    }
    ui_state.pending_focus = Some((idx, sel_a, sel_b));
}

fn style_at_caret(block: &RichBlock, char_idx: usize) -> InlineStyle {
    if block.styles.is_empty() {
        return InlineStyle::default();
    }
    if char_idx > 0 {
        block
            .styles
            .get(char_idx - 1)
            .copied()
            .unwrap_or_default()
    } else {
        block.styles.first().copied().unwrap_or_default()
    }
}

fn effective_inline_style(
    block: &RichBlock,
    selection: Option<(usize, usize)>,
    typing_style: InlineStyle,
) -> InlineStyle {
    if let Some((a, b)) = selection {
        let lo = a.min(b).min(block.styles.len());
        let hi = a.max(b).min(block.styles.len());
        if lo < hi {
            let slice = &block.styles[lo..hi];
            return InlineStyle {
                bold: slice.iter().all(|s| s.bold),
                italic: slice.iter().all(|s| s.italic),
                code: slice.iter().all(|s| s.code),
            };
        }
    }
    typing_style
}

/// Renders one WYSIWYG block (visual prefix/frame + live-styled `TextEdit`).
fn render_wysiwyg_block(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    block: &mut RichBlock,
    opts: &BlockRenderOpts<'_>,
) -> (egui::Response, Option<(usize, usize)>, bool) {
    let mut checkbox_toggled = false;
    let kind = block.kind.clone();

    match kind {
        BlockKind::CodeBlock { .. } => {
            let inner = Frame::new()
                .fill(tokens.bg_canvas)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    render_block_text_edit(ui, tokens, block, opts)
                });
            let (resp, cur) = inner.inner;
            (resp, cur, false)
        }
        BlockKind::Quote => {
            let inner = Frame::new()
                .fill(color_with_alpha(tokens.accent_primary, 14))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Margin {
                    left: 12,
                    right: 8,
                    top: 4,
                    bottom: 4,
                })
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    render_block_text_edit(ui, tokens, block, opts)
                });
            let rect = inner.response.rect;
            ui.painter().rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(rect.left() + 1.0, rect.top() + 2.0),
                    egui::pos2(rect.left() + 4.0, rect.bottom() - 2.0),
                ),
                CornerRadius::same(2),
                tokens.accent_primary,
            );
            let (resp, cur) = inner.inner;
            (resp, cur, false)
        }
        BlockKind::BulletItem => {
            let (resp, cur) = ui
                .horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("•")
                            .size(13.5)
                            .strong()
                            .color(tokens.accent_primary),
                    );
                    render_block_text_edit(ui, tokens, block, opts)
                })
                .inner;
            (resp, cur, false)
        }
        BlockKind::NumberedItem => {
            let (resp, cur) = ui
                .horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(format!("{}.", opts.numbered_index))
                            .size(12.5)
                            .strong()
                            .color(tokens.accent_primary),
                    );
                    render_block_text_edit(ui, tokens, block, opts)
                })
                .inner;
            (resp, cur, false)
        }
        BlockKind::CheckItem { checked } => {
            let mut val = checked;
            let (resp, cur) = ui
                .horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_space(2.0);
                    let cb_resp = ui
                        .checkbox(&mut val, "")
                        .on_hover_text("Toggle checklist item");
                    enhance_checkbox_focus(ui, &cb_resp, tokens);
                    if cb_resp.changed() {
                        checkbox_toggled = true;
                    }
                    render_block_text_edit(ui, tokens, block, opts)
                })
                .inner;
            if checkbox_toggled {
                block.kind = BlockKind::CheckItem { checked: val };
            }
            (resp, cur, checkbox_toggled)
        }
        BlockKind::Heading(_) | BlockKind::Paragraph => {
            let (resp, cur) = render_block_text_edit(ui, tokens, block, opts);
            (resp, cur, false)
        }
    }
}

fn render_block_text_edit(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    block: &mut RichBlock,
    opts: &BlockRenderOpts<'_>,
) -> (egui::Response, Option<(usize, usize)>) {
    let tokens_copy = *tokens;
    let kind_copy = block.kind.clone();
    let styles_copy = block.styles.clone();
    let paint_unfocused_all_selection = opts.paint_unfocused_all_selection;

    let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap_width: f32| {
        let job = build_block_layout_job(buf.as_str(), &kind_copy, &styles_copy, &tokens_copy, wrap_width);
        let mut galley = ui.painter().layout_job(job);
        if paint_unfocused_all_selection && !buf.as_str().is_empty() {
            let all_range = CCursorRange::select_all(&galley);
            egui::text_selection::visuals::paint_text_selection(
                &mut galley,
                ui.visuals(),
                &all_range,
                None,
            );
        }
        galley
    };

    let mut te = egui::TextEdit::multiline(&mut block.text)
        .id(opts.edit_id)
        .desired_rows(1)
        .desired_width(f32::INFINITY)
        .frame(Frame::NONE)
        .layouter(&mut layouter);

    if !opts.hint_text.is_empty() {
        te = te.hint_text(opts.hint_text);
    }

    // Only CodeBlock lets egui insert raw newlines on Enter; all other blocks
    // handle Enter structurally above to split/continue blocks.
    if !matches!(block.kind, BlockKind::CodeBlock { .. }) {
        te = te.return_key(Some(KeyboardShortcut::new(
            Modifiers::ALT,
            egui::Key::Enter,
        )));
    }

    let output = te.show(ui);
    if let Some(label) = opts.accessible_label {
        output.response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), label)
        });
    }
    let cursor = output.cursor_range.map(|r| {
        let a: usize = r.primary.index.into();
        let b: usize = r.secondary.index.into();
        (a, b)
    });
    ((*output.response).clone(), cursor)
}

/// Builds the live WYSIWYG `LayoutJob` for a single block (zero syntax markers).
///
/// Invariant: `job.text == text` byte-for-byte.
pub fn build_block_layout_job(
    text: &str,
    kind: &BlockKind,
    styles: &[InlineStyle],
    tokens: &ThemeTokens,
    wrap_width: f32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;

    if text.is_empty() {
        return job;
    }

    if matches!(kind, BlockKind::CodeBlock { .. }) {
        job.append(
            text,
            0.0,
            TextFormat {
                font_id: FontId::monospace(12.0),
                color: tokens.text_primary,
                ..Default::default()
            },
        );
        return job;
    }

    let (base_size, base_bold, base_italic, base_color, strikethrough): (
        f32,
        bool,
        bool,
        Color32,
        bool,
    ) = match kind {
        BlockKind::Heading(1) => (17.0, true, false, tokens.text_primary, false),
        BlockKind::Heading(2) => (15.2, true, false, tokens.text_primary, false),
        BlockKind::Heading(_) => (14.0, true, false, tokens.text_primary, false),
        BlockKind::Quote => (13.0, false, true, tokens.text_secondary, false),
        BlockKind::CheckItem { checked: true } => (13.0, false, false, tokens.text_muted, true),
        _ => (13.0, false, false, tokens.text_primary, false),
    };

    let chars_with_idx: Vec<(usize, char)> = text.char_indices().collect();
    let total = chars_with_idx.len();
    let mut i = 0;

    while i < total {
        // Highlight {{TEMPLATE_VAR}} pills automatically when present.
        let byte_start = chars_with_idx[i].0;
        if text[byte_start..].starts_with("{{")
            && let Some(rel_end) = text[byte_start + 2..].find("}}")
            && rel_end > 0
            && !text[byte_start + 2..byte_start + 2 + rel_end].contains('{')
        {
            let byte_end = byte_start + 2 + rel_end + 2;
            let slice = &text[byte_start..byte_end];
            job.append(
                slice,
                0.0,
                TextFormat {
                    font_id: FontId::monospace((base_size - 1.0).max(11.0)),
                    color: tokens.accent_mint,
                    background: color_with_alpha(tokens.accent_mint, 26),
                    ..Default::default()
                },
            );
            i += slice.chars().count();
            continue;
        }

        let cur_style = styles.get(i).copied().unwrap_or_default();
        let mut j = i + 1;
        while j < total {
            let next_byte = chars_with_idx[j].0;
            if text[next_byte..].starts_with("{{") {
                break;
            }
            let next_style = styles.get(j).copied().unwrap_or_default();
            if next_style != cur_style {
                break;
            }
            j += 1;
        }

        let byte_end = if j < total {
            chars_with_idx[j].0
        } else {
            text.len()
        };

        let fmt = if cur_style.code {
            TextFormat {
                font_id: FontId::monospace((base_size - 1.0).max(11.0)),
                color: tokens.accent_sky,
                background: color_with_alpha(tokens.accent_sky, 26),
                strikethrough: if strikethrough {
                    Stroke::new(1.0, tokens.text_muted)
                } else {
                    Stroke::NONE
                },
                ..Default::default()
            }
        } else {
            let is_bold = base_bold || cur_style.bold;
            let is_italic = base_italic || cur_style.italic;
            TextFormat {
                font_id: if is_bold {
                    FontId::new(base_size, semibold_family())
                } else {
                    FontId::new(base_size, FontFamily::Proportional)
                },
                color: base_color,
                italics: is_italic,
                strikethrough: if strikethrough {
                    Stroke::new(1.0, tokens.text_muted)
                } else {
                    Stroke::NONE
                },
                ..Default::default()
            }
        };

        job.append(&text[byte_start..byte_end], 0.0, fmt);
        i = j;
    }

    job
}

/// Returns true when the first block parsed from `text` is a structured block
/// (heading, bullet/numbered list, checklist, quote, or code block) rather than a plain paragraph.
pub fn starts_with_structured_block(text: &str) -> bool {
    !matches!(
        RichDoc::from_markdown(text).blocks.first().map(|b| &b.kind),
        Some(BlockKind::Paragraph) | None
    )
}

/// Renders read-only rich Markdown using the exact same WYSIWYG typography,
/// inline formatting (real SemiBold, italics, inline code pills, template vars),
/// and block styling as [`rich_text_editor`].
pub fn render_rich_markdown(ui: &mut Ui, tokens: &ThemeTokens, text: &str) {
    let root = image_root(ui.ctx());
    let (body, images) = split_image_references(text, root.as_deref());
    let doc = RichDoc::from_markdown(&body);
    let prev_spacing_y = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 4.0;

    let mut numbered_counter: usize = 0;
    for block in &doc.blocks {
        if block.kind == BlockKind::NumberedItem {
            numbered_counter += 1;
        } else {
            numbered_counter = 0;
        }
        render_readonly_block(ui, tokens, block, numbered_counter);
    }

    if let Some(root) = root.as_deref() {
        for path in &images {
            render_image_preview(ui, tokens, root, path);
        }
    }
    ui.spacing_mut().item_spacing.y = prev_spacing_y;
}

fn render_readonly_block(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    block: &RichBlock,
    numbered_index: usize,
) {
    match &block.kind {
        BlockKind::CodeBlock { .. } => {
            Frame::new()
                .fill(tokens.bg_canvas)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if block.text.is_empty() {
                        ui.add_space(14.0);
                    } else {
                        render_readonly_block_text(ui, tokens, block);
                    }
                });
        }
        BlockKind::Quote => {
            let inner = Frame::new()
                .fill(color_with_alpha(tokens.accent_primary, 14))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Margin {
                    left: 12,
                    right: 8,
                    top: 4,
                    bottom: 4,
                })
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    render_readonly_block_text(ui, tokens, block);
                });
            let rect = inner.response.rect;
            ui.painter().rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(rect.left() + 1.0, rect.top() + 2.0),
                    egui::pos2(rect.left() + 4.0, rect.bottom() - 2.0),
                ),
                CornerRadius::same(2),
                tokens.accent_primary,
            );
        }
        BlockKind::BulletItem => {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                ui.add_space(4.0);
                ui.label(
                    RichText::new("•")
                        .size(13.5)
                        .strong()
                        .color(tokens.accent_primary),
                );
                render_readonly_block_text(ui, tokens, block);
            });
        }
        BlockKind::NumberedItem => {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!("{numbered_index}."))
                        .size(12.5)
                        .strong()
                        .color(tokens.accent_primary),
                );
                render_readonly_block_text(ui, tokens, block);
            });
        }
        BlockKind::CheckItem { checked } => {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add_space(2.0);
                paint_readonly_checkbox(ui, tokens, *checked);
                render_readonly_block_text(ui, tokens, block);
            });
        }
        BlockKind::Heading(_) => {
            render_readonly_block_text(ui, tokens, block);
        }
        BlockKind::Paragraph => {
            if block.text.is_empty() {
                ui.add_space(10.0);
            } else {
                render_readonly_block_text(ui, tokens, block);
            }
        }
    }
}

fn render_readonly_block_text(ui: &mut Ui, tokens: &ThemeTokens, block: &RichBlock) {
    let wrap_width = ui.available_width().max(40.0);
    let job = build_block_layout_job(
        &block.text,
        &block.kind,
        &block.styles,
        tokens,
        wrap_width,
    );
    ui.add(egui::Label::new(job).wrap());
}

fn paint_readonly_checkbox(ui: &mut Ui, tokens: &ThemeTokens, checked: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 16.0), Sense::hover());
    let box_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(13.0, 13.0));
    if checked {
        ui.painter()
            .rect_filled(box_rect, CornerRadius::same(3), tokens.accent_primary);
        let p1 = egui::pos2(box_rect.left() + 3.0, box_rect.top() + 6.8);
        let p2 = egui::pos2(box_rect.left() + 5.6, box_rect.top() + 9.6);
        let p3 = egui::pos2(box_rect.left() + 10.2, box_rect.top() + 3.8);
        ui.painter()
            .line_segment([p1, p2], Stroke::new(1.7, Color32::WHITE));
        ui.painter()
            .line_segment([p2, p3], Stroke::new(1.7, Color32::WHITE));
    } else {
        ui.painter().rect(
            box_rect,
            CornerRadius::same(3),
            tokens.bg_input,
            Stroke::new(1.2, tokens.border_subtle),
            StrokeKind::Inside,
        );
    }
}

fn toolbar_btn_id(base_id: Id, idx: usize) -> Id {
    base_id.with(("wysiwyg_toolbar_btn", idx))
}

fn step_enabled_tool(cur: usize, delta: isize, is_enabled: impl Fn(usize) -> bool) -> usize {
    const COUNT: usize = 9;
    for step in 1..=COUNT {
        let next = if delta >= 0 {
            (cur + step) % COUNT
        } else {
            (cur + COUNT - step) % COUNT
        };
        if is_enabled(next) {
            return next;
        }
    }
    cur
}

#[derive(Clone, Copy)]
enum ToolbarGlyphStyle {
    Bold,
    Italic,
    Mono,
    Regular,
}

#[allow(clippy::too_many_arguments)]
fn toolbar_btn(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id: Id,
    focusable: bool,
    label: &str,
    style: ToolbarGlyphStyle,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let icon_color = if active {
        tokens.text_primary
    } else if tokens.is_dark {
        Color32::from_rgb(0xC8, 0xCF, 0xDE)
    } else {
        tokens.text_secondary
    };
    let mut btn = StyledButton::new(tokens, label, ButtonTone::Ghost)
        .id(id)
        .focusable(focusable)
        .selected(active)
        .text_color(icon_color)
        .corner_radius(5)
        .min_size(egui::vec2(26.0, 24.0))
        .padding(egui::vec2(5.0, 3.0))
        .focus_on_click(false);

    btn = match style {
        ToolbarGlyphStyle::Bold => btn.font_size(12.0).strong(),
        ToolbarGlyphStyle::Italic => btn.font_size(12.0).italics(),
        ToolbarGlyphStyle::Mono => btn.font_size(11.0).monospace(),
        ToolbarGlyphStyle::Regular => btn.font_size(13.0),
    };

    ui.add(btn).on_hover_text(tooltip)
}

fn toolbar_sep(ui: &mut Ui, tokens: &ThemeTokens) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, 14.0), Sense::hover());
    ui.painter().line_segment(
        [
            egui::pos2(rect.center().x, rect.top() + 1.0),
            egui::pos2(rect.center().x, rect.bottom() - 1.0),
        ],
        Stroke::new(1.0, tokens.border_subtle),
    );
}

// ---------------------------------------------------------------------------
// Inline Markdown <-> (plain visible text, per-char InlineStyle) codec
// ---------------------------------------------------------------------------

fn parse_inline_markdown(line: &str) -> (String, Vec<InlineStyle>) {
    let mut text = String::with_capacity(line.len());
    let mut styles = Vec::with_capacity(line.len());
    parse_inline_rec(line, InlineStyle::default(), &mut text, &mut styles);
    (text, styles)
}

fn parse_inline_rec(
    src: &str,
    base: InlineStyle,
    out_text: &mut String,
    out_styles: &mut Vec<InlineStyle>,
) {
    let bytes = src.as_bytes();
    let len = src.len();
    let mut pos = 0;

    while pos < len {
        // 1. Inline code: `...`
        if bytes[pos] == b'`'
            && let Some(rel_end) = src[pos + 1..].find('`')
            && rel_end > 0
        {
            let inner = &src[pos + 1..pos + 1 + rel_end];
            let mut st = base;
            st.code = true;
            out_text.push_str(inner);
            out_styles.extend(std::iter::repeat_n(st, inner.chars().count()));
            pos = pos + 1 + rel_end + 1;
            continue;
        }

        // 2. Bold + italic: ***...***
        if src[pos..].starts_with("***")
            && let Some(rel_end) = src[pos + 3..].find("***")
            && rel_end > 0
        {
            let mut st = base;
            st.bold = true;
            st.italic = true;
            parse_inline_rec(&src[pos + 3..pos + 3 + rel_end], st, out_text, out_styles);
            pos = pos + 3 + rel_end + 3;
            continue;
        }

        // 3. Bold: **...**
        if src[pos..].starts_with("**")
            && let Some(rel_end) = src[pos + 2..].find("**")
            && rel_end > 0
        {
            let mut st = base;
            st.bold = true;
            parse_inline_rec(&src[pos + 2..pos + 2 + rel_end], st, out_text, out_styles);
            pos = pos + 2 + rel_end + 2;
            continue;
        }

        // 4. Italic: *...*
        if bytes[pos] == b'*'
            && !src[pos..].starts_with("**")
            && let Some(rel_end) = find_single_asterisk_close(&src[pos + 1..])
            && rel_end > 0
        {
            let mut st = base;
            st.italic = true;
            parse_inline_rec(&src[pos + 1..pos + 1 + rel_end], st, out_text, out_styles);
            pos = pos + 1 + rel_end + 1;
            continue;
        }

        let ch = src[pos..].chars().next().unwrap();
        out_text.push(ch);
        out_styles.push(base);
        pos += ch.len_utf8();
    }
}

fn serialize_inline_markdown(text: &str, styles: &[InlineStyle]) -> String {
    if text.is_empty() || styles.iter().all(|s| s.is_plain()) {
        return text.to_string();
    }

    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 16);
    let mut i = 0;

    while i < chars.len() {
        let st = styles.get(i).copied().unwrap_or_default();
        let mut j = i + 1;
        while j < chars.len() && styles.get(j).copied().unwrap_or_default() == st {
            j += 1;
        }

        let run: String = chars[i..j].iter().collect();
        if st.code {
            out.push('`');
            out.push_str(&run);
            out.push('`');
        } else if st.bold || st.italic {
            let marker = match (st.bold, st.italic) {
                (true, true) => "***",
                (true, false) => "**",
                (false, true) => "*",
                (false, false) => "",
            };
            // Keep leading/trailing whitespace outside emphasis markers so CommonMark parses cleanly.
            let trimmed = run.trim();
            if trimmed.is_empty() {
                out.push_str(&run);
            } else {
                let lead_len = run.len() - run.trim_start().len();
                let trail_len = run.len() - run.trim_end().len();
                out.push_str(&run[..lead_len]);
                out.push_str(marker);
                out.push_str(trimmed);
                out.push_str(marker);
                out.push_str(&run[run.len() - trail_len..]);
            }
        } else {
            out.push_str(&run);
        }

        i = j;
    }

    out
}

fn find_single_asterisk_close(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'*' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                i += 2;
                continue;
            }
            return Some(i);
        }
        i += 1;
    }
    None
}

fn parse_heading(trimmed: &str) -> Option<(usize, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=4).contains(&hashes) && trimmed.as_bytes().get(hashes) == Some(&b' ') {
        Some((hashes, &trimmed[hashes + 1..]))
    } else {
        None
    }
}

fn parse_checklist(trimmed: &str) -> Option<(bool, &str)> {
    if let Some(rest) = trimmed
        .strip_prefix("- [ ] ")
        .or_else(|| trimmed.strip_prefix("* [ ] "))
    {
        Some((false, rest))
    } else if let Some(rest) = trimmed
        .strip_prefix("- [x] ")
        .or_else(|| trimmed.strip_prefix("- [X] "))
        .or_else(|| trimmed.strip_prefix("* [x] "))
        .or_else(|| trimmed.strip_prefix("* [X] "))
    {
        Some((true, rest))
    } else {
        None
    }
}

fn parse_numbered_list(trimmed: &str) -> Option<(&str, &str)> {
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0
        && trimmed.as_bytes().get(digits) == Some(&b'.')
        && trimmed.as_bytes().get(digits + 1) == Some(&b' ')
    {
        Some((&trimmed[..digits + 1], &trimmed[digits + 2..]))
    } else {
        None
    }
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    if char_idx == 0 {
        return 0;
    }
    s.char_indices()
        .nth(char_idx)
        .map_or(s.len(), |(byte_idx, _)| byte_idx)
}
