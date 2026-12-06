use std::io::{self, Write};

pub(crate) struct BoundedBytes {
    bytes: Vec<u8>,
    limit: usize,
}

impl BoundedBytes {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit,
        }
    }

    pub(crate) fn into_vec(self) -> Vec<u8> {
        self.bytes
    }
}

impl Write for BoundedBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let len = self
            .bytes
            .len()
            .checked_add(bytes.len())
            .filter(|&len| len <= self.limit)
            .ok_or(io::ErrorKind::FileTooLarge)?;
        let capacity = self.bytes.capacity();
        if len > capacity {
            let next_capacity = len.max(capacity.saturating_mul(2)).min(self.limit);
            self.bytes
                .try_reserve_exact(next_capacity - self.bytes.len())
                .map_err(|error| io::Error::new(io::ErrorKind::OutOfMemory, error))?;
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_chunks_and_caps_buffer_growth_at_the_limit() {
        let mut output = BoundedBytes::new(7);
        output.write_all(b"01234").unwrap();
        assert_eq!(
            output.write_all(b"567").unwrap_err().kind(),
            io::ErrorKind::FileTooLarge
        );
        assert_eq!(output.bytes, b"01234");
        output.write_all(b"56").unwrap();
        assert!(output.bytes.capacity() <= 7);
        assert_eq!(output.into_vec(), b"0123456");
    }
}
