//! Dual-reference 4-gram speculative draft proposer for dictation polishing.
//! During polishing, most output tokens are copied verbatim from either the raw
//! dictation `source` or an earlier `previous` polish pass. Matching up to a 4-gram
//! suffix lets `llama.cpp` verify up to 15 tokens in a single forward pass (< 0.5s target).

pub type Token = i32;

/// Maximum suffix length aligned against reference sequences.
pub const MAX_MATCH: usize = 4;

#[derive(Debug, Clone)]
pub struct SingleReference<'a> {
    tokens: &'a [Token],
    cursor: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Alignment {
    matched: usize,
    continue_at: usize,
}

impl<'a> SingleReference<'a> {
    pub fn new(tokens: &'a [Token]) -> Self {
        Self { tokens, cursor: 0 }
    }

    /// Finds the longest suffix of `output` (up to `MAX_MATCH`) occurring in `self.tokens`,
    /// breaking ties by choosing the occurrence closest to `self.cursor`.
    fn align(&self, output: &[Token]) -> Option<Alignment> {
        let max_len = MAX_MATCH.min(output.len());
        for matched in (1..=max_len).rev() {
            let tail = &output[output.len() - matched..];
            let best = self
                .tokens
                .windows(matched)
                .enumerate()
                .filter(|(_, w)| *w == tail)
                .map(|(start, _)| start + matched)
                .min_by_key(|end| end.abs_diff(self.cursor));
            if let Some(continue_at) = best {
                return Some(Alignment {
                    matched,
                    continue_at,
                });
            }
        }
        None
    }

    /// Proposes the continuation slice after the aligned tail and advances `cursor`.
    /// Returns `None` when the model just emitted novel punctuation/edits not present
    /// in the reference (avoiding wasted batch verification passes).
    pub fn propose(&mut self, output: &[Token]) -> Option<(usize, &'a [Token])> {
        let al = self.align(output)?;
        self.cursor = al.continue_at;
        let rest = &self.tokens[al.continue_at..];
        (!rest.is_empty()).then_some((al.matched, rest))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DraftProposal<'a> {
    pub tokens: &'a [Token],
    pub matched: usize,
    pub from_previous: bool,
}

#[derive(Debug, Clone)]
pub struct DualReference<'a> {
    previous: SingleReference<'a>,
    source: SingleReference<'a>,
}

impl<'a> DualReference<'a> {
    pub fn new(previous: &'a [Token], source: &'a [Token]) -> Self {
        Self {
            previous: SingleReference::new(previous),
            source: SingleReference::new(source),
        }
    }

    /// Aligns both `previous` and `source`, selecting the longer n-gram match.
    /// Prefers `previous` on equal match length since it already contains punctuation.
    pub fn propose(&mut self, output: &[Token]) -> Option<DraftProposal<'a>> {
        let prev = self.previous.propose(output);
        let src = self.source.propose(output);
        match (prev, src) {
            (Some((pm, pt)), Some((sm, _))) if pm >= sm => Some(DraftProposal {
                tokens: pt,
                matched: pm,
                from_previous: true,
            }),
            (_, Some((sm, st))) => Some(DraftProposal {
                tokens: st,
                matched: sm,
                from_previous: false,
            }),
            (Some((pm, pt)), None) => Some(DraftProposal {
                tokens: pt,
                matched: pm,
                from_previous: true,
            }),
            (None, None) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realigns_after_skipped_filler_and_pauses_on_novel_punctuation() {
        let source = [1, 2, 99, 99, 3, 4, 5];
        let mut r = SingleReference::new(&source);
        assert_eq!(r.propose(&[1, 2]).unwrap().1, &[99, 99, 3, 4, 5]);
        assert!(r.propose(&[1, 2, 500]).is_none());
        assert_eq!(r.propose(&[1, 2, 500, 3]).unwrap().1, &[4, 5]);
    }

    #[test]
    fn repeated_tokens_pick_occurrence_nearest_cursor() {
        let source = [7, 1, 7, 2, 7, 3];
        let mut r = SingleReference::new(&source);
        assert_eq!(r.propose(&[7, 1]).unwrap().1, &[7, 2, 7, 3]);
        assert_eq!(r.propose(&[7, 1, 7, 2, 7]).unwrap().1, &[3]);
    }

    #[test]
    fn dual_reference_prefers_previous_on_tie() {
        let prev = [10, 100, 20, 30];
        let src = [10, 20, 30, 40];
        let mut dual = DualReference::new(&prev, &src);
        let p = dual.propose(&[10]).unwrap();
        assert!(p.from_previous);
        assert_eq!(p.tokens, &[100, 20, 30]);
    }
}
