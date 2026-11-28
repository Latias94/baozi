use std::ops::Range;

use super::{MAX_VARINT_BYTES, write_varint, zigzag_delta};

const NEXT: u8 = 0;
const FREE: u8 = 15;
const HISTORY_SIZE: usize = 16;

// Common pairs of sequential and recently seen vertices. The last two slots are reserved.
pub(super) const CODE_AUX_TABLE: [u8; 16] = [
    0x00, 0x01, 0x02, 0x03, 0x10, 0x20, 0x30, 0x12, 0x21, 0x13, 0x31, 0x23, 0x32, 0x11, 0, 0,
];
pub(super) const MAX_TRIANGLE_PAYLOAD: usize = 1 + 3 * MAX_VARINT_BYTES;

#[derive(Default)]
struct History<T> {
    entries: [Option<T>; HISTORY_SIZE],
    cursor: usize,
}

impl<T: Copy + PartialEq> History<T> {
    fn push(&mut self, value: T) {
        self.entries[self.cursor] = Some(value);
        self.cursor = (self.cursor + 1) % HISTORY_SIZE;
    }

    fn find(&self, value: T, mut ages: Range<u8>) -> Option<u8> {
        ages.find(|&age| {
            let slot = (self.cursor + HISTORY_SIZE - 1 - usize::from(age)) % HISTORY_SIZE;
            self.entries[slot] == Some(value)
        })
    }
}

#[derive(Default)]
pub(super) struct TriangleEncoder {
    next: u32,
    last: u32,
    edges: History<[u32; 2]>,
    vertices: History<u32>,
}

impl TriangleEncoder {
    pub(super) fn encode(&mut self, triangle: [u32; 3], output: &mut Vec<u8>) -> u8 {
        let [a, b, _] = triangle;
        let restart = self.next != 0 && triangle == [0, 1, 2];
        if restart {
            self.next = 0;
        } else if let Some(edge) = self.edges.find([a, b], 0..15) {
            // Referencing either of the other edges would rotate the triangle.
            return self.encode_edge(triangle, edge, output);
        }
        self.encode_explicit(triangle, restart, output)
    }

    fn encode_edge(&mut self, [a, b, c]: [u32; 3], edge: u8, output: &mut Vec<u8>) -> u8 {
        let selector = if c == self.next {
            self.next = self.next.wrapping_add(1);
            NEXT
        } else if let Some(age) = self.vertices.find(c, 1..13) {
            age
        } else if c == self.last.wrapping_sub(1) {
            self.last = c;
            13
        } else if c == self.last.wrapping_add(1) {
            self.last = c;
            14
        } else {
            self.write_free_vertex(c, output);
            FREE
        };

        if matches!(selector, NEXT | 13..=15) {
            self.vertices.push(c);
        }
        self.edges.push([c, b]);
        self.edges.push([a, c]);
        (edge << 4) | selector
    }

    fn encode_explicit(&mut self, [a, b, c]: [u32; 3], restart: bool, output: &mut Vec<u8>) -> u8 {
        let first = if a == self.next { NEXT } else { FREE };
        let next_for_b = self.next.wrapping_add(u32::from(first == NEXT));
        let second = self.auxiliary_selector(b, next_for_b);
        let next_for_c = next_for_b.wrapping_add(u32::from(second == NEXT));
        let mut third = self.auxiliary_selector(c, next_for_c);
        if first == FREE && second == NEXT && third == NEXT {
            // A literal zero auxiliary byte resets `next` even when the first vertex is free.
            third = FREE;
        }
        self.next = next_for_c.wrapping_add(u32::from(third == NEXT));

        let auxiliary = (second << 4) | third;
        let table_index = if first == NEXT && !restart {
            CODE_AUX_TABLE[..14]
                .iter()
                .position(|&entry| entry == auxiliary)
        } else {
            None
        };
        let code = if let Some(index) = table_index {
            0xf0 | index as u8
        } else {
            output.push(auxiliary);
            if first == NEXT { 0xfe } else { 0xff }
        };

        for (vertex, selector) in [(a, first), (b, second), (c, third)] {
            if selector == FREE {
                self.write_free_vertex(vertex, output);
            }
            if matches!(selector, NEXT | FREE) {
                self.vertices.push(vertex);
            }
        }
        self.edges.push([b, a]);
        self.edges.push([c, b]);
        self.edges.push([a, c]);
        code
    }

    fn auxiliary_selector(&self, vertex: u32, next: u32) -> u8 {
        if vertex == next {
            NEXT
        } else {
            self.vertices
                .find(vertex, 0..14)
                .map_or(FREE, |age| age + 1)
        }
    }

    fn write_free_vertex(&mut self, vertex: u32, output: &mut Vec<u8>) {
        write_varint(output, zigzag_delta(vertex, self.last));
        self.last = vertex;
    }
}
