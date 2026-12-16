//! One browser layout for a set of DOM text probes.
//!
//! Callers queue every uncached probe, write those nodes, then read
//! `getBoundingClientRect` once. A second probe of the same font, numeric
//! variant and text is not written again, and a cached probe is not written
//! at all. The module does not touch the DOM, so the host tests the plan.

use std::collections::HashSet;

/// Why a probe is measured in the DOM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum DomKind {
    /// `font-variant-numeric` text. The read width is the run's width.
    Numeric,
    /// An emoji cluster. The read width is compared with canvas.
    Emoji,
}

/// One hidden DOM probe.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct DomProbe {
    pub(crate) kind: DomKind,
    pub(crate) font: String,
    pub(crate) numeric: String,
    pub(crate) text: String,
}

impl DomProbe {
    pub(crate) fn numeric(font: &str, numeric: &str, text: &str) -> Self {
        Self {
            kind: DomKind::Numeric,
            font: font.to_owned(),
            numeric: numeric.to_owned(),
            text: text.to_owned(),
        }
    }

    pub(crate) fn emoji(font: &str, text: &str) -> Self {
        Self {
            kind: DomKind::Emoji,
            font: font.to_owned(),
            numeric: "normal".to_owned(),
            text: text.to_owned(),
        }
    }
}

/// The probes a single reflow must write, in write order.
///
/// `cached` is true when the width is already known. Duplicates collapse.
/// The caller writes `writes` and then reads one width per write.
pub(crate) fn plan_reflow(
    requests: &[DomProbe],
    mut cached: impl FnMut(&DomProbe) -> bool,
) -> Vec<DomProbe> {
    let mut seen = HashSet::new();
    let mut writes = Vec::new();
    for probe in requests {
        if probe.text.is_empty() || cached(probe) || !seen.insert(probe.clone()) {
            continue;
        }
        writes.push(probe.clone());
    }
    writes
}

/// Characters and adjacent pairs [`crate::text::css::figure_width`] measures.
pub(crate) fn figure_parts(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut prev: Option<usize> = None;
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        parts.push(text[i..end].to_owned());
        if let Some(start) = prev {
            parts.push(text[start..end].to_owned());
        }
        prev = Some(i);
    }
    parts
}
