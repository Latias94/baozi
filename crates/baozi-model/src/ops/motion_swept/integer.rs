//! Signed integer arithmetic for the exact trajectory polynomials.

use std::cmp::Ordering::{self, Equal, Greater, Less};

use crate::budget::{overflow, product};
use crate::error::ModelError;

use super::Work;

const INLINE_WORDS: usize = 2;
const WORD_BITS: usize = u64::BITS as usize;

#[derive(Clone)]
enum Magnitude {
    Inline([u64; INLINE_WORDS], usize),
    Heap(Vec<u64>),
}

#[derive(Clone)]
pub(super) struct Integer {
    magnitude: Magnitude,
    negative: bool,
}

impl Default for Integer {
    fn default() -> Self {
        Self::word(0)
    }
}

impl Integer {
    pub(super) fn word(word: u64) -> Self {
        Self {
            magnitude: Magnitude::Inline([word, 0], usize::from(word != 0)),
            negative: false,
        }
    }

    fn zeros(len: usize, negative: bool, work: &mut Work<'_>) -> Result<Self, ModelError> {
        let magnitude = if len <= INLINE_WORDS {
            Magnitude::Inline([0; INLINE_WORDS], len)
        } else {
            work.integer_words(len)?;
            let mut digits = Vec::new();
            digits.try_reserve_exact(len).map_err(|_| overflow())?;
            digits.resize(len, 0);
            Magnitude::Heap(digits)
        };
        Ok(Self {
            magnitude,
            negative,
        })
    }

    fn words(&self) -> &[u64] {
        match &self.magnitude {
            Magnitude::Inline(words, len) => &words[..*len],
            Magnitude::Heap(words) => words,
        }
    }

    fn words_mut(&mut self) -> &mut [u64] {
        match &mut self.magnitude {
            Magnitude::Inline(words, len) => &mut words[..*len],
            Magnitude::Heap(words) => words,
        }
    }

    fn trim(&mut self) {
        let len = self
            .words()
            .iter()
            .rposition(|&word| word != 0)
            .map_or(0, |i| i + 1);
        match &mut self.magnitude {
            Magnitude::Inline(_, used) => *used = len,
            Magnitude::Heap(words) if len <= INLINE_WORDS => {
                let mut inline = [0; INLINE_WORDS];
                inline[..len].copy_from_slice(&words[..len]);
                self.magnitude = Magnitude::Inline(inline, len);
            }
            Magnitude::Heap(words) => words.truncate(len),
        }
    }

    pub(super) fn sign(&self) -> Ordering {
        if self.is_zero() {
            Equal
        } else if self.negative {
            Less
        } else {
            Greater
        }
    }

    pub(super) fn is_zero(&self) -> bool {
        self.words().is_empty()
    }

    pub(super) fn negate(&mut self) {
        self.negative = !self.negative;
    }

    pub(super) fn add(&self, rhs: &Self, work: &mut Work<'_>) -> Result<Self, ModelError> {
        self.sum(rhs, false, work)
    }

    pub(super) fn sub(&self, rhs: &Self, work: &mut Work<'_>) -> Result<Self, ModelError> {
        self.sum(rhs, true, work)
    }

    fn sum(&self, rhs: &Self, subtract: bool, work: &mut Work<'_>) -> Result<Self, ModelError> {
        if rhs.is_zero() {
            return Ok(self.clone());
        }
        let rhs_negative = rhs.negative ^ subtract;
        if self.is_zero() {
            return Ok(Self {
                magnitude: rhs.magnitude.clone(),
                negative: rhs_negative,
            });
        }
        let [a, b] = [self.words(), rhs.words()];
        if self.negative == rhs_negative {
            let mut result = Self::zeros(a.len().max(b.len()) + 1, self.negative, work)?;
            let mut carry = 0u128;
            for (i, word) in result.words_mut().iter_mut().enumerate() {
                carry += u128::from(a.get(i).copied().unwrap_or(0))
                    + u128::from(b.get(i).copied().unwrap_or(0));
                *word = carry as u64;
                carry >>= WORD_BITS;
            }
            result.trim();
            return Ok(result);
        }
        let (high, low, negative) = match a
            .len()
            .cmp(&b.len())
            .then_with(|| a.iter().rev().cmp(b.iter().rev()))
        {
            Greater => (a, b, self.negative),
            Less => (b, a, rhs_negative),
            Equal => return Ok(Self::default()),
        };
        let mut result = Self::zeros(high.len(), negative, work)?;
        let mut borrow = false;
        for (i, word) in result.words_mut().iter_mut().enumerate() {
            let (value, first) = high[i].overflowing_sub(low.get(i).copied().unwrap_or(0));
            let (value, second) = value.overflowing_sub(u64::from(borrow));
            *word = value;
            borrow = first || second;
        }
        result.trim();
        Ok(result)
    }

    pub(super) fn mul(&self, rhs: &Self, work: &mut Work<'_>) -> Result<Self, ModelError> {
        let [a, b] = [self.words(), rhs.words()];
        if a.is_empty() || b.is_empty() {
            return Ok(Self::default());
        }
        let negative = self.negative ^ rhs.negative;
        if a == [1] || b == [1] {
            let magnitude = if a == [1] {
                &rhs.magnitude
            } else {
                &self.magnitude
            };
            return Ok(Self {
                magnitude: magnitude.clone(),
                negative,
            });
        }
        let large = product(a.len(), b.len())? > 32;
        let mut result = Self::zeros(a.len() + b.len(), negative, work)?;
        let words = result.words_mut();
        for (i, &left) in a.iter().enumerate() {
            if large {
                work.step(b.len().div_ceil(8))?;
            }
            let mut carry = 0u128;
            for (j, &right) in b.iter().enumerate() {
                carry += u128::from(left) * u128::from(right) + u128::from(words[i + j]);
                words[i + j] = carry as u64;
                carry >>= WORD_BITS;
            }
            words[i + b.len()] = carry as u64;
        }
        result.trim();
        Ok(result)
    }

    pub(super) fn shl(&self, shift: usize, work: &mut Work<'_>) -> Result<Self, ModelError> {
        if self.is_zero() || shift == 0 {
            return Ok(self.clone());
        }
        let [whole, offset] = [shift / WORD_BITS, shift % WORD_BITS];
        let words = self.words();
        let mut result = Self::zeros(
            words.len() + whole + usize::from(offset != 0),
            self.negative,
            work,
        )?;
        let shifted = &mut result.words_mut()[whole..];
        if offset == 0 {
            shifted.copy_from_slice(words);
        } else {
            for (i, &word) in words.iter().enumerate() {
                shifted[i] |= word << offset;
                shifted[i + 1] = word >> (WORD_BITS - offset);
            }
        }
        result.trim();
        Ok(result)
    }

    pub(super) fn trailing_zeros(&self) -> Option<usize> {
        self.words()
            .iter()
            .position(|&word| word != 0)
            .map(|i| i * WORD_BITS + self.words()[i].trailing_zeros() as usize)
    }

    pub(super) fn shr(&mut self, shift: usize) {
        if self.is_zero() || shift == 0 {
            return;
        }
        let [whole, offset] = [shift / WORD_BITS, shift % WORD_BITS];
        let words = self.words_mut();
        for i in 0..words.len() {
            words[i] = words.get(i + whole).copied().unwrap_or(0) >> offset;
            if offset != 0 {
                words[i] |= words.get(i + whole + 1).copied().unwrap_or(0) << (WORD_BITS - offset);
            }
        }
        self.trim();
    }
}
