//! Line geometry of tracked text, independent of any font or window.

use std::ops::Range;

/// What happens to text that is wider than its box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Overflow {
    /// One line at its natural width.
    Visible,
    /// One line that ends with an ellipsis.
    Truncate,
    /// As many lines as the width needs.
    Wrap,
}

/// The clusters of one shaped line: for each, where it starts in the text and
/// on the untracked line. A cluster is the smallest unit tracking can
/// separate, so it is also the unit of wrapping and truncation.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Clusters {
    bytes: Vec<usize>,
    starts: Vec<f32>,
    spaces: Vec<bool>,
    width: f32,
}

impl Clusters {
    /// Builds clusters from `(text index, x)` glyph marks in any order.
    /// `width` is the untracked advance of the whole line.
    pub(crate) fn new(
        marks: impl IntoIterator<Item = (usize, f32)>,
        text: &str,
        width: f32,
    ) -> Self {
        let mut marks: Vec<(usize, f32)> = marks.into_iter().collect();
        marks.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        marks.dedup_by_key(|mark| mark.0);
        Clusters {
            spaces: marks
                .iter()
                .map(|mark| text.get(mark.0..).is_some_and(|rest| rest.starts_with(' ')))
                .collect(),
            bytes: marks.iter().map(|mark| mark.0).collect(),
            starts: marks.iter().map(|mark| mark.1).collect(),
            width,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.bytes.len()
    }

    /// The position of the cluster that starts at text index `byte`.
    pub(crate) fn rank(&self, byte: usize) -> Option<usize> {
        self.bytes.binary_search(&byte).ok()
    }

    /// Untracked x of cluster `rank`, or the line's end for `len()`.
    pub(crate) fn start(&self, rank: usize) -> f32 {
        self.starts.get(rank).copied().unwrap_or(self.width)
    }

    /// Width of the clusters in `range` with `tracking` between each pair.
    /// No tracking follows the last cluster, so the box ends at its glyph.
    pub(crate) fn span_width(&self, range: Range<usize>, tracking: f32) -> f32 {
        if range.is_empty() {
            return 0.0;
        }
        let gaps = (range.len() - 1) as f32;
        (self.start(range.end) - self.start(range.start) + tracking * gaps).max(0.0)
    }

    /// The word ranges of the line: maximal runs without a space.
    fn words(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let mut next = 0;
        std::iter::from_fn(move || {
            let start = (next..self.len()).find(|&rank| !self.spaces[rank])?;
            let end = (start..self.len()).find(|&rank| self.spaces[rank]).unwrap_or(self.len());
            next = end;
            Some(start..end)
        })
    }

    /// Greedy line ranges no wider than `max_width`. Lines break at spaces,
    /// which are dropped at the break; a word wider than a line breaks
    /// between clusters. There is always at least one range, so an empty
    /// line keeps its height.
    pub(crate) fn wrap(&self, tracking: f32, max_width: f32) -> Vec<Range<usize>> {
        let mut lines = Vec::new();
        let mut line: Option<Range<usize>> = None;
        for mut word in self.words() {
            if let Some(current) = line.take() {
                let joined = current.start..word.end;
                if self.span_width(joined.clone(), tracking) <= max_width {
                    line = Some(joined);
                    continue;
                }
                lines.push(current);
            }
            while word.len() > 1 && self.span_width(word.clone(), tracking) > max_width {
                let fit = (word.start + 1..word.end)
                    .rev()
                    .find(|&end| self.span_width(word.start..end, tracking) <= max_width)
                    .unwrap_or(word.start + 1);
                lines.push(word.start..fit);
                word = fit..word.end;
            }
            line = Some(word);
        }
        lines.push(line.unwrap_or(0..0));
        lines
    }

    /// How many leading clusters stay when the line must fit `max_width`
    /// with an ellipsis after them, or `None` when the whole line fits. The
    /// kept part never ends in a space.
    pub(crate) fn truncate(
        &self,
        tracking: f32,
        max_width: f32,
        ellipsis_width: f32,
    ) -> Option<usize> {
        if self.span_width(0..self.len(), tracking) <= max_width {
            return None;
        }
        (0..self.len()).rev().find(|&kept| {
            kept == 0
                || (!self.spaces[kept - 1]
                    && self.truncated_width(kept, tracking, ellipsis_width) <= max_width)
        })
    }

    fn truncated_width(&self, kept: usize, tracking: f32, ellipsis_width: f32) -> f32 {
        if kept == 0 {
            ellipsis_width
        } else {
            self.span_width(0..kept, tracking) + tracking + ellipsis_width
        }
    }

    fn widest_word(&self, tracking: f32) -> f32 {
        self.words().map(|word| self.span_width(word, tracking)).fold(0.0, f32::max)
    }
}

/// One painted line: a range of clusters of one paragraph.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Span {
    pub(crate) paragraph: usize,
    pub(crate) range: Range<usize>,
    /// Whether an ellipsis follows the range. `width` includes it.
    pub(crate) truncated: bool,
    pub(crate) width: f32,
}

/// The cluster geometry of a whole text element and how it overflows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Paragraphs {
    /// One entry per hard line; a single entry unless the text wraps.
    pub(crate) clusters: Vec<Clusters>,
    pub(crate) tracking: f32,
    pub(crate) ellipsis_width: f32,
    pub(crate) overflow: Overflow,
}

impl Paragraphs {
    /// The lines for a box `max_width` wide, or for unlimited width.
    pub(crate) fn layout(&self, max_width: Option<f32>) -> Vec<Span> {
        let max_width = max_width.unwrap_or(f32::INFINITY);
        let tracking = self.tracking;
        let mut spans = Vec::new();
        for (paragraph, clusters) in self.clusters.iter().enumerate() {
            let whole = 0..clusters.len();
            let span = |range: Range<usize>| Span {
                paragraph,
                width: clusters.span_width(range.clone(), tracking),
                range,
                truncated: false,
            };
            match self.overflow {
                Overflow::Visible => spans.push(span(whole)),
                Overflow::Truncate => {
                    spans.push(match clusters.truncate(tracking, max_width, self.ellipsis_width) {
                        None => span(whole),
                        Some(kept) => Span {
                            paragraph,
                            range: 0..kept,
                            truncated: true,
                            width: clusters.truncated_width(kept, tracking, self.ellipsis_width),
                        },
                    })
                }
                Overflow::Wrap => {
                    spans.extend(clusters.wrap(tracking, max_width).into_iter().map(span))
                }
            }
        }
        spans
    }

    /// The width the text asks for when its container sizes itself to the
    /// narrowest content: the widest word for wrapping text, the whole line
    /// otherwise. A truncating line asks for its whole width too, so that a
    /// container sized by its content never truncates it; truncation happens
    /// only where a definite width is narrower than the line.
    pub(crate) fn min_content_width(&self) -> f32 {
        let per_paragraph = |clusters: &Clusters| match self.overflow {
            Overflow::Visible | Overflow::Truncate => {
                clusters.span_width(0..clusters.len(), self.tracking)
            }
            Overflow::Wrap => clusters.widest_word(self.tracking),
        };
        self.clusters.iter().map(per_paragraph).fold(0.0, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clusters for `text` where every character advances 10 px.
    fn mono(text: &str) -> Clusters {
        let marks: Vec<_> =
            text.char_indices().enumerate().map(|(n, (byte, _))| (byte, n as f32 * 10.0)).collect();
        let width = marks.len() as f32 * 10.0;
        Clusters::new(marks, text, width)
    }

    fn paragraphs(text: &str, overflow: Overflow, tracking: f32) -> Paragraphs {
        Paragraphs {
            clusters: text.split('\n').map(mono).collect(),
            tracking,
            ellipsis_width: 10.0,
            overflow,
        }
    }

    fn texts<'a>(text: &'a str, clusters: &Clusters, lines: &[Range<usize>]) -> Vec<&'a str> {
        let byte = |rank: usize| clusters.bytes.get(rank).copied().unwrap_or(text.len());
        lines.iter().map(|line| &text[byte(line.start)..byte(line.end)]).collect()
    }

    #[test]
    fn tracking_sits_between_clusters_only() {
        let c = mono("abcd");
        assert_eq!(c.span_width(0..4, 0.0), 40.0);
        assert_eq!(c.span_width(0..4, -1.0), 37.0);
        assert_eq!(c.span_width(1..3, -1.0), 19.0);
        assert_eq!(c.span_width(2..3, -1.0), 10.0);
        assert_eq!(c.span_width(2..2, -1.0), 0.0);
    }

    #[test]
    fn glyphs_of_one_cluster_share_a_rank() {
        // A base and a mark at the same text index, reported out of order.
        let c = Clusters::new([(2, 22.0), (0, 0.0), (2, 20.0), (1, 10.0)], "ab\u{e9}", 30.0);
        assert_eq!(c.len(), 3);
        assert_eq!(c.rank(2), Some(2));
        assert_eq!(c.start(2), 20.0);
        assert_eq!(c.rank(3), None);
        assert_eq!(c.start(3), 30.0);
    }

    #[test]
    fn wrap_breaks_at_spaces_and_drops_them() {
        let text = "one two three four";
        let c = mono(text);
        assert_eq!(texts(text, &c, &c.wrap(0.0, 80.0)), ["one two", "three", "four"]);
        assert_eq!(texts(text, &c, &c.wrap(0.0, 1000.0)), [text]);
        assert_eq!(texts(text, &c, &c.wrap(0.0, 130.0)), ["one two three", "four"]);
    }

    #[test]
    fn wrap_counts_tracking_when_fitting() {
        let text = "one two three";
        let c = mono(text);
        // "one two three" is 130 px untracked and 118 px with -1 px tracking.
        assert_eq!(c.wrap(0.0, 120.0).len(), 2);
        assert_eq!(c.wrap(-1.0, 120.0).len(), 1);
    }

    #[test]
    fn wrap_keeps_korean_words_whole() {
        let text = "노이즈 캔슬링 켜짐";
        let c = mono(text);
        assert_eq!(texts(text, &c, &c.wrap(0.0, 70.0)), ["노이즈 캔슬링", "켜짐"]);
        assert_eq!(texts(text, &c, &c.wrap(0.0, 40.0)), ["노이즈", "캔슬링", "켜짐"]);
    }

    #[test]
    fn wrap_splits_a_word_wider_than_the_line() {
        let text = "ab abcdefgh";
        let c = mono(text);
        assert_eq!(texts(text, &c, &c.wrap(0.0, 30.0)), ["ab", "abc", "def", "gh"]);
        // A box narrower than one character still makes progress.
        assert_eq!(c.wrap(0.0, 5.0).len(), 10);
    }

    #[test]
    fn wrap_keeps_one_line_for_empty_text() {
        assert_eq!(mono("").wrap(0.0, 100.0), vec![0..0]);
        assert_eq!(mono("   ").wrap(0.0, 100.0), vec![0..0]);
    }

    #[test]
    fn truncate_leaves_room_for_the_ellipsis() {
        let c = mono("abcdefgh");
        assert_eq!(c.truncate(0.0, 80.0, 10.0), None);
        // Seven characters and the ellipsis would be 80 px; 79 px fits six.
        assert_eq!(c.truncate(0.0, 79.0, 10.0), Some(6));
        assert_eq!(c.truncate(0.0, 15.0, 10.0), Some(0));
        assert_eq!(c.truncate(0.0, 0.0, 10.0), Some(0));
    }

    #[test]
    fn truncate_does_not_end_on_a_space() {
        let c = mono("abc defgh");
        // "abc " and the ellipsis is 50 px, but the space is given up.
        assert_eq!(c.truncate(0.0, 50.0, 10.0), Some(3));
    }

    #[test]
    fn layout_follows_the_overflow_mode() {
        let visible = paragraphs("one two three", Overflow::Visible, 0.0);
        assert_eq!(visible.layout(Some(50.0)).len(), 1);
        assert_eq!(visible.layout(Some(50.0))[0].width, 130.0);

        let truncated = paragraphs("one two three", Overflow::Truncate, 0.0);
        let spans = truncated.layout(Some(75.0));
        assert_eq!(spans.len(), 1);
        assert!(spans[0].truncated);
        assert_eq!(spans[0].range, 0..6);
        assert_eq!(spans[0].width, 70.0);
        assert!(!truncated.layout(None)[0].truncated);

        let wrapped = paragraphs("one two three\nfour", Overflow::Wrap, 0.0);
        let spans = wrapped.layout(Some(75.0));
        assert_eq!(spans.iter().map(|span| span.paragraph).collect::<Vec<_>>(), [0, 0, 1]);
        assert_eq!(spans.iter().map(|span| span.width).collect::<Vec<_>>(), [70.0, 50.0, 40.0]);
        assert_eq!(wrapped.layout(None).len(), 2);
    }

    #[test]
    fn min_content_width_depends_on_the_overflow_mode() {
        assert_eq!(paragraphs("one three", Overflow::Visible, 0.0).min_content_width(), 90.0);
        assert_eq!(paragraphs("one three", Overflow::Truncate, 0.0).min_content_width(), 90.0);
        assert_eq!(paragraphs("one three", Overflow::Wrap, 0.0).min_content_width(), 50.0);
        assert_eq!(paragraphs("one three", Overflow::Wrap, -1.0).min_content_width(), 46.0);
    }
}
