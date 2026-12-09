# Security policy

sunspec-kit will read register images read from devices from files and other parties. On any input, each of these
is a bug; please report it privately:

- a panic, a hang, or unbounded memory;
- a value decoded without its scale factor or not-implemented marker applied;
- a control write produced outside the model's limits.

## Reporting

Please report vulnerabilities privately through
[GitHub security advisories](https://github.com/hupe1980/sunspec-kit/security/advisories/new)
rather than a public issue.

## Supported versions

Until 1.0, only the latest release receives fixes.
