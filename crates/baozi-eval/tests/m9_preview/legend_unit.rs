use std::fmt::Write;

use super::{Label, LegendText, write_label};

#[test]
fn legend_shortens_at_scalar_boundaries_and_keeps_the_visible_rank() {
    let label = Label {
        path: "Pièce/支架-01",
        ordinal: 2,
    };
    let mut word = LegendText::new();
    write_label(&mut word, label, 13);
    assert_eq!(word.bytes(), b"PI?CE/??-01#2");

    let mut short = LegendText::new();
    write!(short, "#1 ").unwrap();
    write_label(&mut short, label, 9);
    assert_eq!(short.bytes(), b"#1 P...#2");
}
