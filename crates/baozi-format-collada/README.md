# baozi-format-collada

Import COLLADA 1.4 and 1.5 documents into Baozi scenes. Register `ColladaImporter`
directly or enable `baozi/format-collada` to use the built-in format registry.

Node-local `<asset><unit>` settings scale authored node translations, including
animation keys, into the document's scene unit. Descendants inherit the
setting unless they supply another unit. A node-local `<up_axis>` that differs
from the scene axis produces a `collada.asset` diagnostic in lenient mode and
fails in strict mode.

## Custom properties

Custom property capture is disabled by default. Pass
`ImportOptions::new().with_option(CustomPropertiesOptions::CaptureAll)` to a
read method that accepts `ImportOptions`, such as `Importer::read_bytes_with`.
`PrefixAllowlist` matches case-sensitive prefixes of the authored leaf element
name, including any XML namespace prefix. For example, `studio:keep_` matches
`<studio:keep_owner>` anywhere within a supported technique.

The importer captures `<extra><technique profile="…">` attached directly to a
node, geometry, mesh body, material, or the `COLLADA` document root. It writes the
properties to the projected node, logical mesh, material, or scene metadata.
`collada.extra` maps each profile to slash-delimited element paths relative to
the technique. Each path maps to an array of strings in document order, even
for a single occurrence. For example, two `<tag>` leaves inside `<build>` in
the `STUDIO` profile yield the following metadata.

```json
{
  "collada.extra": {
    "STUDIO": {
      "build/tag": ["001", "approved"]
    }
  }
}
```

Capture is limited to leaf text in techniques with a nonblank profile. Values
are XML-decoded strings with their original whitespace. Each retained leaf
occurrence, including one stored on a projected node copy or material variant,
counts toward `max_custom_properties`. Storage counts toward both
`max_custom_property_bytes` and `max_total_bytes`. Exceeding any limit fails the
import in either mode.
