use super::bridge::new_comment;
use super::geometry::{drawn_text_box_rect, page_rotation, text_box_rect};
use super::state::{ComposerKind, PageCx};
use super::{CommentPrefs, CommentTool, DocInfo, DocView, Edit, LineEnding, Markup, NoteIcon, Rect, Shape};
use craft::review::ui::Avatar;
use craft::ui::buttons::Button;
use craft::ui::contract::overlay::{Dismiss, Outside};
use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _, clicked};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::popover::Popover;
use craft::ui::runtime::{focus::Initial, overlay::CloseReason};
use craft::ui::style::TypeRole;
use craft::ui::text::TextField;

/// The floating composer card (new note, new text box, edit). Returns the edit to apply.
pub(crate) fn composer(ui: &mut egui::Ui, view: &mut DocView, info: &DocInfo, prefs: &CommentPrefs) -> Option<Edit> {
    let c = view.session.comments.composer.as_ref()?;
    let page = c.page;
    // Scrolled away: keep the draft until the page is back.
    let xf = view.page_xform(page)?;
    let cx = PageCx { page, xf: &xf, info, prefs, allowed: true, hidden: false };
    let mut anchor = Some(cx.to_screen(c.at));
    let viewport = view.viewport_rect();
    let typewriter_edit = matches!(c.kind, ComposerKind::Edit(index) if info.annotations.iter().any(|a|
        a.page == page && a.index == index && a.subtype == "FreeText" && a.intent.as_deref() == Some("FreeTextTypeWriter")
    ));
    let c = view.session.comments.composer.as_mut()?;
    let title = match c.kind {
        ComposerKind::Note => "Sticky note",
        ComposerKind::TextNote { .. } => "Add comment",
        ComposerKind::TextBox { .. } => "Text box",
        ComposerKind::Callout { .. } => "Callout",
        ComposerKind::Caret { .. } => "Inserted text",
        ComposerKind::Replace => "Replacement text",
        ComposerKind::Edit(_) => "Edit comment",
    };
    // Its comment scrolled out of the document: keep the draft until it is back, rather than
    // pushing the card into the window over the mode bar and toolbar (#4021). An edited comment
    // that is only partly scrolled away keeps its card, at the nearest point inside the document.
    if let Some(at) = anchor
        && !viewport.contains(at)
    {
        let part_visible = matches!(c.kind, ComposerKind::Edit(index) if edited_in_view(&cx, index, viewport));
        if part_visible {
            anchor = Some(at.clamp(viewport.min, viewport.max));
        } else {
            return None;
        }
    }
    let hint = match c.kind {
        ComposerKind::TextBox { .. } | ComposerKind::Callout { .. } => tl!("Type text"),
        ComposerKind::Caret { .. } => tl!("Text to insert"),
        ComposerKind::Replace => tl!("Replacement text"),
        _ => tl!("Add a comment"),
    };
    let anchor = anchor?;
    let title = tl!(title);
    let editing = matches!(c.kind, ComposerKind::Edit(_));
    let mut open = true;
    let mut discard = false;
    let mut post = None;
    // Unlike a transient popup, this card owns unsaved document work. A command (such as
    // Zoom) may move its anchor, but may not dismiss it or clear its text.
    let shown = Popover::new(title, Bind::bound(&mut open))
        .at_point(anchor)
        .initial_focus(Initial::Default)
        .overlay(|overlay| overlay.dismiss(Dismiss::new().outside(Outside::Keep).commands(false)))
        .show(ui, |ui, _| {
            Stack::new().show(ui, |ui, _| {
                Row::new().fill_width().show(ui, |ui, _| {
                    let _ = Avatar::new(prefs.author.as_str()).show(ui);
                    Stack::new().fill_width().show(ui, |ui, _| {
                        Text::new(title).role(TypeRole::BodyStrong).show(ui);
                        Text::new(prefs.author.clone()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
                    });
                });
                let field = TextField::new(hint, Bind::bound(&mut c.text)).lines(3).max_lines(3).placeholder(hint).submits().default_stop();
                let field = if editing { field.keep_caret_on_open() } else { field }.show(ui);
                discard |= field.escaped;
                let text = if typewriter_edit { c.text.as_str() } else { c.text.trim_end() };
                let can_post = editing || !text.is_empty();
                if field.submitted && field.submit_mods.cmd && can_post {
                    post = Some(text.to_owned());
                }
                Row::new().show(ui, |ui, _| {
                    let label = if editing { tl!("Save") } else { tl!("Post") };
                    if clicked(&Button::new(label).enabled(can_post).show(ui)) && can_post {
                        post = Some(text.to_owned());
                    }
                    discard |= clicked(&Button::new(tl!("Cancel")).show(ui));
                });
            });
        });
    if let Some(post) = post {
        return finish(view, info, prefs, post);
    }
    if discard || shown.output.closed == Some(CloseReason::Escape) {
        view.session.comments.composer = None;
    }
    None
}

/// The text of the open composer, if posting it would change the document.
pub(crate) fn unposted(view: &DocView, info: &DocInfo) -> Option<String> {
    let c = view.session.comments.composer.as_ref().filter(|c| !c.text.trim().is_empty())?;
    let ComposerKind::Edit(index) = c.kind else { return Some(c.text.trim_end().to_owned()) };
    let comment = info.annotations.iter().find(|a| a.page == c.page && a.index == index)?;
    let typewriter = comment.subtype == "FreeText" && comment.intent.as_deref() == Some("FreeTextTypeWriter");
    let text = if typewriter { c.text.as_str() } else { c.text.trim_end() };
    let before = comment.contents.as_deref().unwrap_or_default();
    (text != before && c.text != before).then(|| text.to_owned())
}

/// Closes the composer and gives the edit that posts `text`.
pub(crate) fn finish(view: &mut DocView, info: &DocInfo, prefs: &CommentPrefs, text: String) -> Option<Edit> {
    let c = view.session.comments.composer.take()?;
    let page = c.page;
    match c.kind {
        ComposerKind::Edit(index) => {
            info.annotations.iter().any(|a| a.page == page && a.index == index).then_some(Edit::SetAnnotationContents { page, index, text })
        }
        ComposerKind::Note => {
            view.session.comments.tool_done = true;
            Some(new_comment(page, prefs, CommentTool::Note, Shape::Note { at: c.at, icon: NoteIcon::Comment }, text))
        }
        ComposerKind::TextNote { quads } => {
            view.session.comments.tool_done = true;
            Some(new_comment(page, prefs, CommentTool::Highlight, Shape::TextMarkup { kind: Markup::Highlight, quads }, text))
        }
        ComposerKind::TextBox { size } => {
            view.session.comments.tool_done = true;
            let rotation = page_rotation(info, page);
            let border = prefs.style(CommentTool::TextBox).width;
            let font_size = prefs.font_size(CommentTool::TextBox).unwrap_or(12.0);
            let rect = match (size, info.pages.get(page)) {
                (Some(size), Some(p)) => drawn_text_box_rect(p, c.at, size, &text, font_size, border),
                _ => text_box_rect(c.at, &text, font_size, rotation),
            };
            Some(new_comment(page, prefs, CommentTool::TextBox, Shape::TextBox { rect, font_size }, text))
        }
        ComposerKind::Callout { point } => {
            view.session.comments.tool_done = true;
            // A callout's leader and box stay in user-space axes (its appearance isn't turned).
            let font_size = prefs.font_size(CommentTool::Callout).unwrap_or(10.0);
            let rect = text_box_rect(c.at, &text, font_size, 0);
            let knee = pdfcraft_engine::callout_knee(rect, point);
            Some(new_comment(page, prefs, CommentTool::Callout, Shape::Callout { rect, knee, point, font_size, ending: LineEnding::OpenArrow }, text))
        }
        ComposerKind::Replace => {
            view.session.comments.tool_done = true;
            let quads = view.session.comments.replace.take()?;
            Some(Edit::ReplaceText {
                page,
                quads,
                text,
                author: prefs.author.clone(),
                strike: prefs.style(CommentTool::ReplaceText),
                // One proposal, one look: the caret, the group's primary, takes the Replace text
                // tool's style as the strikeout does, so a default saved from either part (Make
                // Current Properties Default) applies to the next proposal as a whole.
                caret: prefs.style(CommentTool::ReplaceText),
            })
        }
        ComposerKind::Caret { size } => {
            view.session.comments.tool_done = true;
            let [x, y] = c.at;
            let half = size / 2.0;
            Some(new_comment(page, prefs, CommentTool::Caret, Shape::Caret { rect: [x - half, y - size, x + half, y] }, text))
        }
    }
}

/// Whether comment `index` on the composer's page is at least partly inside `viewport`, as drawn.
pub(crate) fn edited_in_view(cx: &PageCx<'_>, index: usize, viewport: Rect) -> bool {
    cx.info.annotations.iter().any(|a| a.page == cx.page && a.index == index && viewport.intersects(cx.screen_rect(a)))
}
