use std::fmt::{self, Write};

use super::contact;

pub(super) struct PoseLabel<'a>(pub(super) &'a [(&'a str, f64)], pub(super) Option<usize>);

impl fmt::Display for PoseLabel<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return out.write_str("rest");
        }
        for (index, (name, q)) in self.0.iter().enumerate() {
            if self.1.is_some() && index == 4 {
                return out.write_str(", …");
            }
            if index != 0 {
                out.write_str(",")?;
            }
            let name = contact::DiagnosticLabel(name, self.1.unwrap_or(usize::MAX));
            if self.1.is_some() && *q != 0.0 && !(5e-5..1e9).contains(&q.abs()) {
                write!(out, "{name}={q:.4e}")?;
            } else {
                write!(out, "{name}={q:.4}")?;
            }
        }
        Ok(())
    }
}

impl PoseLabel<'_> {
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
