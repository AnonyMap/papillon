# Authorizing a system that runs Papillon

This page is for the people who take Papillon through an authorization: the system owner, the ISSO and ISSM, the security control assessor, and the authorizing official (AO). It says what Papillon is in an authorization boundary, which controls it provides and which stay with you, how to deploy it at DoD Impact Levels 2, 4 and 5 and in a FedRAMP Moderate system, and what evidence it gives you.

> [!IMPORTANT]
> Papillon is software, not a cloud service offering. It holds no FedRAMP authorization, DoD provisional authorization, STIG, Common Criteria certification or FIPS 140 validation of its own. An authorization is granted to **your system**: Papillon deployed on infrastructure you choose, configured and operated by you. This page and the files it points to are meant to make that authorization shorter. Always confirm requirements with your AO and the current DoD Cloud Computing Security Requirements Guide (CC SRG) and FedRAMP baselines.

## Encrypted Text access

System administrators and members of a group assigned a shared task can open the form and see the value delivered to an encrypted field, including a read-only field. Review group membership, administrator access and form authors before using this for sensitive data. A password control only obscures the display. Comparisons can disclose matches across repeated requests.

The additional authenticated data (AAD) is constant. A person with database write access can copy a valid ciphertext to another row under the same key. Restrict and audit database writes. Include the [migration and key rotation procedure](OPERATIONS.md#encrypted-text-maintenance) and old backups in the recovery exercise.

## What's in the box for an assessor

| Artifact | Where | Use it for |
|---|---|---|
| Control implementation statements | [compliance/controls.yaml](compliance/controls.yaml), and the same as a table in [controls.md](compliance/controls.md) | The SSP's control descriptions for the parts Papillon provides |
| OSCAL component definition | `tools/oscal.py` → `target/evidence/…/papillon-component.json` | Importing Papillon's controls into an OSCAL-based SSP tool (eMASS, Xacta, CSAM, Trestle) |
| Software bill of materials | `tools/sbom.py` → CycloneDX 1.6 JSON | CM-8, SR-4, and supply chain review |
| Security checklist | `tools/stig_checklist.py` → `.cklb` for STIG Viewer 3, from [compliance/asd-stig.yaml](compliance/asd-stig.yaml) | A starting point for the Application Security and Development STIG review |
| Configuration check | `papillon security check --profile dod` (or `fedramp-moderate`) | CM-6 evidence that the live settings meet the profile, with the controls each check supports |
| Audit chain check | `papillon audit verify` | AU-9 evidence that no audit record was changed or removed |
| Dependency advisories | `tools/audit.sh` | RA-5 and SI-2 for the software's own dependencies |
| One bundle | `tools/evidence.sh` | All of the above, plus test results and the release binary's SHA-256, in `target/evidence/<date>/` |
| Vulnerability reporting | [SECURITY.md](../SECURITY.md) | How flaws are reported, fixed and announced |

Run `tools/evidence.sh` on the release you deploy, and attach the folder to the authorization package. Re-run it for each release, so continuous monitoring has the same evidence each time.

## The authorization boundary

A Papillon system has these parts. Draw them inside your boundary:

- **Papillon nodes**: one program, run as a systemd service (Ansible) or as pods (Helm). Web nodes serve people; engine nodes run processes and timers. They keep no state of their own.
- **PostgreSQL 17**: all application data, design history and sessions. Each node also writes `logs/audit.csv`, which is why a SIEM belongs in the design. Self-managed (Ansible), CloudNativePG, or a managed service (RDS, Azure Database for PostgreSQL, Cloud SQL) inside the same authorized cloud.
- **Document storage**: the database, a shared volume, or S3-compatible object storage.
- **A TLS-terminating proxy or ingress**: HAProxy (Ansible), or your cluster's ingress. This is the only way in.

Connections leave the boundary only to services you configure: your identity provider, your SIEM, mail relay, an AI service, and the integrations applications use. Each is off until set, and each should be an interconnection in your SSP. Outbound integration calls can't reach internal addresses unless an administrator allows it.

## Who does what

Papillon provides the mechanisms; your organization sets them and operates them; the hosting platform provides the physical and environmental controls. [compliance/controls.yaml](compliance/controls.yaml) has one entry per control, each marked:

- **papillon**: the software does it. Your system inherits it by running Papillon as documented.
- **shared**: Papillon has the mechanism, and you set it to your values and operate it. Most access, audit and authentication controls are here.
- **customer**: yours alone, such as personnel security, physical access, endpoint configuration, contingency plans and incident response.
- **inherited**: from the cloud or data center under its own authorization, such as storage encryption (SC-28), time synchronization (AU-8) and the physical (PE) family.

Controls not listed are outside the software: they belong to your organization's program or the hosting platform.

## Deploying at each level

The level comes from the information the system holds and the mission it supports. These notes are what changes for Papillon; the CC SRG has the full requirements.

### Impact Level 2 (public or non-controlled unclassified information)

- Host in a cloud with a FedRAMP Moderate authorization and DoD IL2 provisional authorization, or on premises in an authorized enclave.
- Sign in through your identity provider. Commercial MFA is acceptable where the AO allows; CAC/PIV through DoD ICAM is the norm for DoD users.
- Set the DoD notice and consent banner (`login.notice`).
- Public portals fit here: they're meant for information that may be public.

### Impact Level 4 (controlled unclassified information)

Everything in IL2, plus:

- Host in a cloud with an IL4 provisional authorization (for example AWS GovCloud, Azure Government, Google Cloud's Assured Workloads for IL4, Oracle Government Cloud), with connection to DoD networks through a Boundary Cloud Access Point (BCAP) as the CC SRG requires for off-premises systems.
- Authenticate DoD people with CAC/PIV through DoD or DAF ICAM ([ICAM.md](ICAM.md)), and turn passwords off (`login.passwords=false`), keeping one break-glass administrator with two-step sign-in.
- Use the FIPS build on FIPS-mode hosts ([ICAM.md](ICAM.md#not-supported-yet), [ANSIBLE.md](ANSIBLE.md#hardened-el9-hosts)) and a validated TLS proxy.
- Encrypt PostgreSQL, document storage and backups with keys managed in the cloud's KMS or HSM.
- Forward audit records to the DoD component's SIEM or the CSSP's collector, and register the system with your Cybersecurity Service Provider.
- Keep AI off, or use a model inside the same IL4 boundary (Bedrock in GovCloud, Azure OpenAI in Azure Government, Vertex in an Assured Workloads folder) and record it as an interconnection. AI requests carry the prompt and the documents a skill sends.
- Set the system marking (`marking.text`, for example `CUI`) so every page shows it in a bar at the top and bottom, and mark individual records in the applications where their content calls for it.

### Impact Level 5 (higher-sensitivity CUI and mission-critical information, including national security systems)

Everything in IL4, plus:

- Host on infrastructure the CC SRG accepts for IL5: dedicated to DoD or federal government tenants, physically or logically separated as the SRG requires (for example the IL5 regions of AWS GovCloud and Azure Government, or a DoD on-premises enclave).
- Administrators must be US citizens with the investigation the SRG requires; that's a personnel control on your side, and Papillon's role separation lets you restrict who is an administrator.
- Use the hardened EL9 roles (`papillon_stig: true`), with fapolicyd and auditd, or a hardened base image from Iron Bank for Kubernetes.
- Keep every interconnection, including AI, inside IL5. If no IL5 AI service is approved, leave AI off.

### FedRAMP Moderate

A FedRAMP Moderate system is a cloud service offered to agencies. If your agency deploys Papillon in an authorized cloud for its own use, the agency authorizes it as an agency system, inheriting the cloud's FedRAMP controls. If you offer Papillon to other agencies as a service, you need your own FedRAMP authorization, and the control statements here are a starting point for the provider's SSP. Use `papillon security check --profile fedramp-moderate`.

## Settings for a DoD system

Start from these, then adjust to your SSP:

```properties
papillon.server.url=https://apps.example.mil
papillon.server.trusted-proxy=true
papillon.login.passwords=false
papillon.login.notice=<the Standard Mandatory DoD Notice and Consent Banner, as your AO approves it>
papillon.login.max-failures=3
papillon.login.lockout-minutes=15
papillon.session.idle-minutes=15
papillon.session.admin-idle-minutes=10
papillon.session.hours=8
papillon.session.max-concurrent=3
papillon.account.inactive-days=35
papillon.password.min-length=15
papillon.password.require-classes=4
papillon.password.history=5
papillon.password.max-age-days=60
papillon.db.tls=verify
papillon.audit.retention-days=365
papillon.marking.text=CUI
```

Then run `papillon security check --profile dod` and keep its output with the SSP. Anything it reports as failing is either a change to make or a deviation to record.

## Continuous monitoring

- **Each release**: run `tools/evidence.sh`, compare the SBOM with the last one, and review `tools/audit.sh` findings. Release notes on GitHub list security fixes.
- **Monthly**: scan hosts and images with your scanner, review accounts (AC-2), and run `papillon audit verify`.
- **On change**: settings changed in the admin console are in the audit log; changes to files are in your configuration control and, on hardened hosts, in auditd.

## Known gaps

What an assessor will find that Papillon doesn't do yet, so you can plan for it in the POA&M:

- No FIPS 140 validation of the whole application: inbound TLS must be a validated proxy, and Argon2id password hashing is not a FIPS-approved algorithm (use CAC/PIV and turn passwords off at IL4 and above).
- No mutual TLS client authentication at Papillon itself; CAC is through the identity provider.
- SAML sign-ins started at the identity provider and SAML single logout aren't supported.
- Field-level security covers database-backed record types. Record types backed by an expression rule can't hide fields; hide them in the rule instead.
- Not yet assessed against a live DoD environment. Expect findings, and report them as [SECURITY.md](../SECURITY.md) describes.
