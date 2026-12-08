use std::fmt::{self, Write};

use super::contact;

#[derive(Clone, Copy)]
pub(super) struct PoseLabel<'a> {
    pub(super) values: &'a [(&'a str, f64)],
    at_rest: bool,
    diagnostic: bool,
}

impl fmt::Display for PoseLabel<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.at_rest {
            return out.write_str("rest");
        }
        let max_name_bytes = if self.diagnostic { 48 } else { usize::MAX };
        for (index, (name, q)) in self.values.iter().enumerate() {
            if self.diagnostic && index == 4 {
                return out.write_str(", …");
            }
            if index != 0 {
                out.write_str(",")?;
            }
            let name = contact::DiagnosticLabel(name, max_name_bytes);
            if self.diagnostic && *q != 0.0 && !(5e-5..1e9).contains(&q.abs()) {
                write!(out, "{name}={q:.4e}")?;
            } else {
                write!(out, "{name}={q:.4}")?;
            }
        }
        Ok(())
    }
}

impl<'a> PoseLabel<'a> {
    pub(super) fn new(values: &'a [(&'a str, f64)], at_rest: bool) -> Self {
        Self {
            values,
            at_rest,
            diagnostic: false,
        }
    }

    pub(super) fn diagnostic(self) -> Self {
        Self {
            diagnostic: true,
            ..self
        }
    }

    pub(super) fn bytes(&self) -> Option<usize> {
        struct ByteCount(usize);

        impl Write for ByteCount {
            fn write_str(&mut self, text: &str) -> fmt::Result {
                self.0 = self.0.checked_add(text.len()).ok_or(fmt::Error)?;
                Ok(())
            }
        }

        let mut count = ByteCount(0);
        write!(count, "{self}").ok()?;
        Some(count.0)
    }
}
