# Baozi

Baozi retains authored asset semantics in an owned Scene and makes geometry conversion and application packing explicit.

## Language

**Source domain**:
The owner and cardinality of an authored attribute: Vertex, Corner, Face or Instance. Equal values in different source domains do not establish shared source identity.

**Corner**:
One ordered occurrence of a source vertex in a primitive. Separate corners may share a vertex while retaining different UVs, normals or other fields.

**Face**:
One source surface element, including an entire polygon before explicit triangulation. A facet normal belongs to that face even when its draw tuples repeat the value at several corners.

**Draw partition**:
An ordered primitive segment with one topology, material assignment and complete channel profile. Several draw partitions may belong to one source object.

**Authoring batch**:
The source-shaped data a format submits to construct a Scene. Absent domains can receive truthful defaults; supplied source identities and finer locators remain authoritative.

**Height binding**:
A scalar bump-map use with dimensionless strength. It retains height data without declaring a tangent-space normal or a displacement measured in Scene units.

**Parser admission**:
A bounded amount of source or semantic work admitted before the format processes it. Admission establishes attempted work, not evidence that processing completed.

**Host-observed work**:
An action whose actual execution and completion the host can observe, such as reading a resource or constructing retained Scene data. Its completed work is distinct from parser admission.

**Scene generation**:
One immutable, validated state of a Scene. A successful edit produces a new generation; a failed edit preserves the source generation.

**Publication**:
The transfer of one complete owned Scene after its import or edit and final validation and control accept the result. One publication counts one Scene output; submitting a candidate alone does not publish it.
