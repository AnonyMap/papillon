# Security policy

## Reporting a vulnerability

Please don't open a public issue for a security problem. Report it privately through GitHub: on the repository's **Security** tab, choose **Report a vulnerability**. Include the version or commit, what you did, what happened, and what an attacker could gain.

You'll get an answer within a week. We'll agree a date for disclosure with you, normally within 90 days, and credit you in the advisory unless you'd rather not be named.

## Supported versions

Fixes go into the newest release. Papillon has no long-term support branches yet, so upgrade to the newest release to get a fix. Rolling upgrades apply it without downtime ([OPERATIONS.md](docs/OPERATIONS.md#upgrade)).

## How fixes are announced

Each fix is published as a GitHub security advisory with a CVE where one applies, naming the affected versions and the fixed release. Watch the repository's releases and advisories to be told.

## For assessors

[docs/AUTHORIZATION.md](docs/AUTHORIZATION.md) explains how Papillon fits into a system's authorization, which controls it provides, and the evidence it produces: an SBOM, an OSCAL component definition, a security checklist and a configuration check.
