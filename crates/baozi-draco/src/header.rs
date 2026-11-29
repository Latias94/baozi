use baozi_import::ImportError;

use crate::{
    bitstream::Stream,
    budget::{Budget, check},
    invalid,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Method {
    Sequential,
    Edgebreaker,
}

pub(crate) fn read<'a>(
    bytes: &'a [u8],
    budget: &mut Budget,
) -> Result<(Method, Stream<'a>), ImportError> {
    let mut stream = Stream::new(bytes);
    if stream.take(5)? != b"DRACO" {
        return Err(invalid("invalid signature"));
    }
    if stream.take(2)? != [2, 2] {
        return Err(invalid("only mesh bitstream version 2.2 is supported"));
    }
    if stream.byte()? != 1 {
        return Err(invalid("expected triangular mesh geometry"));
    }
    let method = match stream.byte()? {
        0 => Method::Sequential,
        1 => Method::Edgebreaker,
        _ => return Err(invalid("unknown connectivity encoding")),
    };
    match stream.take(2)? {
        [0, 0] => {}
        [0, 0x80] => metadata(&mut stream, budget)?,
        _ => return Err(invalid("unknown header flags")),
    }
    Ok((method, stream))
}

fn metadata(stream: &mut Stream<'_>, budget: &mut Budget) -> Result<(), ImportError> {
    let start = stream.remaining().len();
    let roots = stream.count()?;
    let mut records = 0;
    for _ in 0..roots {
        stream.count()?; // Attribute unique ID.
        metadata_node(stream, &mut records, 0)?;
    }
    metadata_node(stream, &mut records, 0)?;
    let bytes = start - stream.remaining().len();
    check("Draco metadata bytes", bytes as u64, 1 << 20)?;
    budget.work(bytes as u64 + records as u64)?;
    // The backend stores names, payloads and map nodes until the mesh is dropped.
    budget.retain(bytes as u64 * 4 + records as u64 * 512)
}

fn metadata_node(
    stream: &mut Stream<'_>,
    records: &mut usize,
    depth: usize,
) -> Result<(), ImportError> {
    check("Draco metadata depth", depth as u64, 32)?;
    let entries = stream.count()?;
    check(
        "Draco metadata records",
        (*records as u64) + entries as u64 + 1,
        4096,
    )?;
    *records += entries + 1;
    for _ in 0..entries {
        metadata_name(stream)?;
        let bytes = stream.count()?;
        check("Draco metadata entry bytes", bytes as u64, 1 << 20)?;
        stream.take(bytes)?;
    }
    let children = stream.count()?;
    check(
        "Draco metadata records",
        (*records as u64) + children as u64,
        4096,
    )?;
    for _ in 0..children {
        metadata_name(stream)?;
        metadata_node(stream, records, depth + 1)?;
    }
    Ok(())
}

fn metadata_name(stream: &mut Stream<'_>) -> Result<(), ImportError> {
    let len = usize::from(stream.byte()?);
    std::str::from_utf8(stream.take(len)?).map_err(|_| invalid("invalid metadata name"))?;
    Ok(())
}
