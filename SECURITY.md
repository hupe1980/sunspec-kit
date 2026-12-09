# Security policy

sunspec-kit decodes register images that come from devices, captures and other parties,
and turns controls into writes that change what a device feeds into the grid. On any input,
each of these is a bug; please report it privately:

- a panic, a hang, or memory that grows with anything but the input's length;
- a value decoded without its scale factor or not-implemented value applied;
- a control write produced outside the point's type, range or access, or to a point the
  plan did not name;
- a report that calls a write verified when the registers do not read back as planned.

## Reporting

Please report vulnerabilities privately through
[GitHub security advisories](https://github.com/hupe1980/sunspec-kit/security/advisories/new)
rather than a public issue.

## Supported versions

Until 1.0, only the latest release receives fixes.
