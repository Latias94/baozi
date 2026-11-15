# Locate the executable pages newly mapped by complete endpoints

Current small-model first use reaches substantially more pages of Baozi's main executable
than Assimp's. Three fresh children per case produce identical new-page sets: OBJ Prepare
adds 25 pages / 400 KiB for Baozi versus two / 32 KiB for Assimp; STL Import adds 49 / 784 KiB
versus four / 64 KiB. A second complete operation adds no main-image pages in either engine.
All eighteen children, thirty-six complete operations and thirty-six maintained analytical
and precision checks pass.

This locates actual task mappings rather than inferring executed pages from symbol sizes or
file-cache residency. It does not price those mappings, prove that every overlapping function
executes, or establish a new ordinary speedup. Production remains `d7f2322`; its
[complete timing and RSS qualification](2026-11-15-resource-writer-closure.md) remains current.

## Verify the query before using it

The earlier default mincore alias experiment did not distinguish a new file mapping from
shared file-cache state. Read the SDK's `mach_vm_page_query` and upstream Apple XNU's task,
VM-map and Unix VM implementations before selecting the current query.
`vm.self_region_footprint` changes the querying task's page-accounting mode; it is not a
system-wide VM-policy change.

The host feasibility test creates two fresh read-only aliases of its own executable. With the
saved task setting temporarily enabled, their first two page dispositions are initially
`[0, 0]`. Reading only the first alias's first page changes that alias to `[133, 0]`, while
the untouched alias stays `[0, 0]`. The SDK present mask is one and the page size is 16,384 B.
Restore the prior task setting, zero. This verifies the necessary task-mapping distinction
on this host; upstream source is not asserted to match its kernel revision line for line.

The private SDK helper queries only the main image's `__TEXT`, using its actual dyld header,
slide and segment bounds. Fixed storage admits at most 1,024 pages and is initialized before
any model call. It neither changes page permissions nor installs signals, touches target
pages, traverses all loaded images or allocates a per-page event stream.

## Preserve the complete operations

Keep ordinary Rust 1.95 O3, ThinLTO, CGU1, System allocation and unwinding. Freeze the same
880 production/consumer inputs. Only the owned isolated consumer copy receives the existing
endpoint-reader overlay; restore that copy exactly after building. Main-tree sources do not
change. The native caller links the unchanged Assimp 6.0.6 F32 static library,
SHA-256 `44ff73f87bc68864057d50401693b4de02c3aff860ef0a5c5d606fa2325fa485`.
Both private builds finish without warnings.

Capture page dispositions immediately before and after the original complete memory endpoint.
Each fresh child runs twice, creating a new import, Scene and operation each time. Prepare
still follows its own complete import. Serialize only after both operations. Compare both
observations with the maintained analytical and precision validator and require their
non-time summaries to agree. No build, test or sampler overlaps collection.

Diagnostic executable identities are:

| Engine | SHA-256 | File bytes | `__text` bytes |
| --- | --- | ---: | ---: |
| Baozi | `c6d733341fb48086e3291c77e84e4064a909848bbdf30ade5f01674675918305` | 5,478,064 | 3,998,828 |
| Assimp | `9a58f93713de64df8f09a2b56ea67413b4d3e2bd2a0b166dcdadeee465ca59e4` | 1,527,456 | 917,320 |

These instrumented callers differ from the qualified ordinary executables. Their timings
are ineligible for performance claims. Query cost is outside the original wall clock, but
the query can still affect process state; no overhead subtraction is attempted.

## Actual new-page sets

All three children agree within every series. The first interval loses no mappings and
the second adds none. The [six-row export](2026-11-15-endpoint-text-mappings.csv) retains
all 107 page addresses across the six series, normalized by the executable's actual ASLR slide.
Addresses and overlap belong only to the corresponding diagnostic executable.

| Memory endpoint | Baozi new pages / KiB | Baozi page sections | Assimp new pages / KiB | Assimp page sections |
| --- | ---: | --- | ---: | --- |
| OBJ1 Prepare | 25 / 400 | 24 text, one constant | 2 / 32 | two text |
| OBJ1024 Prepare | 25 / 400 | same addresses as OBJ1 | 2 / 32 | same addresses as OBJ1 |
| STL1 Import | 49 / 784 | 47 text, two constant | 4 / 64 | three text, one partly cstring |

The new observation identifies main-image mappings directly. The earlier
[net VM counters](2026-11-15-first-use-vm.md) used a different executable and observation:
their external-byte totals must not be subtracted from these page totals to price other images.
Main `__TEXT` also includes constants and strings, so all its mapped pages are not instruction
pages.

## Connect pages to real responsibilities

OBJ's new text pages span selection planning, the geometry writer, generated-normal work,
the current edit transaction, retention/control and cleanup. A bounded agent examines four
linked bodies on three actual pages, `0x100374000`, `0x100378000` and `0x100380000`.
The outer `GeometryFields` factory really executes closed host construction inside a generic
catch. The nested `GeometryDirectory` factory is the alternative branch, and does not execute
for these fixtures. The neighboring ProfileState factory also does not execute: existing
metadata owners are unchanged. The fourth body is reservation cleanup, not another catch.
This rejects treating all three factory spans as repeated current business execution.
The review selects zero source cuts.

STL's new pages span format selection, submission, actual construction, relations,
profile/resource observations and operation completion. Two pages overlap the large
deformation builder, and two overlap `write_payload`; that makes their actual entry and
absent-domain behavior concrete source questions. It does not prove that all their branches
run. Likewise, pages overlapping OBJ, PLY or ASCII-STL functions also contain shared helpers
and small binary-STL functions. A neighboring large symbol alone is not evidence that binary
STL executes the ASCII path.

## Follow-up source reviews

Two further independent bounded reviews finish without selecting an implementation cut.
They compare the actual current source with the pinned Assimp checkout, and introduce no
product changes or new execution.

For this exact 134-byte binary STL, OBJ's detector reaches UTF-8 classification and rejects
the definite invalid sequence at offset 94. It never reaches line, float or index parsing.
STL reads the four facet-count bytes and accepts the exact `84 + 50 * 1 == 134` length
relation before its text fallback. Assimp normally selects a unique extension handler
without invoking all format probes. Adopting that shortcut would change Baozi's
registration-independent ambiguity contract; the mapped OBJ body does not establish
a removable full-text parse under the existing contract.

The empty-domain review uses the already captured source-coverage export, rather than
running another instrumented model. Exact source path, entry line and concrete Import
identity distinguish real entries from zero-count placeholder instances. In STL1 Import,
deformation measurement/build/allocation/final reconciliation enter once each, and animation
measurement/build enter once each. Both inline-retention factories also enter once.
Deformation's authored descriptor/row loops and animation's clip/channel writer loops have
zero counts. The current implicit-default representation therefore does not execute the
nonempty deformation algorithms whose large symbol overlaps the pages.

Direct empty Vec payloads are possible, but the current table fields also require their
attributed inline wrapper. A payload-only shortcut would keep the common factory.
Removing the factory would require a separate ownership/API decision, with its real
budget and control obligations identified. The
[earlier optional-domain experiment](2026-11-13-empty-domains.md) already removed historical
shared owners and their construction without a repeated ordinary gain. Today's inline
representation does not justify repeating it from a static page overlap.

These results rule out two specific path interpretations, not all future construction
improvements. No new ordinary comparison, workspace run or archive campaign is necessary:
all 880 qualified production inputs still match exactly. Keep real semantic rejection,
capacity admission, source facts, Validate/DraftBuilt and cancellation. A new removable
responsibility needs its own ordinary comparison; these findings do not select another
linker-order, inline, cold, type-erasure or owner-layout sweep. The four repeated small
timing breaches remain open.

Machine-local `endpoint-text-mappings-20261115-*` retains the SDK helper, private callers,
source inventory, build manifest, eighteen raw child outputs, sections, symbol spans and
per-page overlaps. `task-page-query-20261115-*` retains the host feasibility receipt and
downloaded Apple source identities. The bounded catch review is
`.git/baozi-review/format-depth-execution/actual-mapped-prepare-catch-boundaries.md`.
The two follow-up reviews are `actual-mapped-stl-detection.md` and
`actual-mapped-empty-domains.md` in the same machine-local directory. All three agents
are closed.
