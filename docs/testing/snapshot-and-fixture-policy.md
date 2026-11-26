# Fixture Policy

Use small handcrafted fixtures for format boundaries and independent expected values. Retain
real upstream assets with their original notices and source revision so downstream coverage is
reproducible. Tests can inspect public `Scene` data directly. Compare indices, attribute domains,
resource behavior and numeric tolerances that matter to the output contract.

Keep regression inputs in the nearest format test or fuzz corpus. Generated performance inputs
belong to the workload generator, with independent analytic scene facts in the manifest. Retain
benchmark reports as build artifacts.
