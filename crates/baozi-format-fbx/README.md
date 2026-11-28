# baozi-format-fbx

Import FBX 7.x documents into an owned Baozi scene. Register `FbxImporter` with
`baozi_import::Importer`, or enable `baozi/format-fbx` to use the built-in
registry. Both the ASCII and binary decoders use Baozi's import limits and
cooperative cancellation.
