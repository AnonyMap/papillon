# Papillon with DAF and DoD ICAM

This guide is for cloud engineers who run Papillon for the Department of the Air Force (DAF) or another DoD component, and need it to use the enterprise Identity, Credential and Access Management (ICAM) services instead of its own passwords.

Papillon has not been through DAF ICAM onboarding or any DoD assessment. This guide maps what the public DAF ICAM material asks of applications onto Papillon's settings, so onboarding is configuration rather than code. Check every point against what your onboarding team and your authorizing official require.

## What DAF ICAM expects of an application

The DAF ICAM program's public briefing (PA Release 66ABG-2025-0047) describes:

- **One enterprise identity provider (IdP)** for single sign-on. Applications move from their own sign-in, or from other IdPs, to it.
- **Automated account provisioning and deprovisioning** from an identity governance (IGA) service, replacing manual DD Form 2875 account requests.
- **The CAC as the primary authenticator**, with other authenticators for people who have no CAC.
- **Attribute-based access control (ABAC)**, with ICAM as the attribute authority, as a foundation for Zero Trust.
- **Non-person entities**, such as services and APIs, with identities of their own.
- **Federation** with DoD's enterprise ICAM and mission partners, handled by the IdP.

Public contract notices describe the platform as Okta (identity provider) and SailPoint IdentityIQ (governance). Papillon uses only open standards for both: OpenID Connect or SAML 2.0 for sign-in, and SCIM 2.0 for provisioning. It doesn't depend on either product.

## How Papillon meets each one

| DAF ICAM expects | In Papillon | Settings |
|---|---|---|
| Sign-in through the enterprise IdP | OpenID Connect (recommended) or SAML 2.0 | `sso.oidc.*`, or Admin → Sign-in |
| No shared client secrets | `private_key_jwt`: Papillon signs a short assertion with its own private key, and the IdP checks it with the public key | `sso.oidc.client-auth=private_key_jwt` |
| CAC as the authenticator | The IdP asks for the CAC. Papillon never sees the certificate, only the IdP's signed answer, and can require that answer to say a smart card was used | `sso.oidc.required-auth`, `sso.oidc.acr-values`; hide Papillon's password form: `login.passwords=false` |
| Automated provisioning and deprovisioning | SCIM 2.0: users, groups, and the enterprise extension's department and manager | Admin → Sign-in → SCIM tokens |
| Deprovisioning takes effect at once | Turning an account off ends all of that person's sessions immediately. Accounts are never deleted, so the audit trail keeps their name | — |
| Attributes drive access | Group membership rules on Department, Supervisor and Username. Provider groups can set roles and keep Papillon groups in step | Admin → Groups → Rules; `sso.oidc.groups-claim`, `admin-groups`, `designer-groups`, `managed-groups` |
| Non-person entities | A service gets an access token from the IdP, for example with the client credentials grant, and calls Papillon's APIs with it. Papillon maps it to a service account in an allowed group. Or a Papillon API key with an expiry | `sso.oidc.api-audience`, `api-user-claim`, `api-group`; Admin → API keys |
| Notice and consent before access | A notice everyone must accept on the sign-in page, before password or single sign-on | `login.notice`, `login.notice-title`, `login.notice-button` |
| Session limits | Separate idle limits for users and administrators, and an absolute limit | `session.idle-minutes`, `session.admin-idle-minutes`, `session.hours` |
| Audit to the SIEM | Sign-ins, failures, provisioning and administrative changes in `audit.csv`. The server log goes to standard output | [VM forwarding](ANSIBLE.md#siem-forwarding) sends both over authenticated TLS with `papillon_siem_enabled` |
| Trust in DoD PKI | Extra certificate authorities for calls to the IdP | `sso.oidc.ca-file` |

## Set it up

### 1. Register with the onboarding team

Start at the DAF ICAM site (`https://usaf.dps.mil/sites/DAF-ICAM/`, reachable only from DoD networks) with **Register**. The onboarding team then sends the Onboarding Questionnaire. Papillon's answers, with `https://apps.example.mil` standing in for your `server.url`:

| They ask for | Papillon's answer |
|---|---|
| Protocol | OpenID Connect, authorization code flow with PKCE (S256), confidential client |
| Redirect (callback) URI | `https://apps.example.mil/suite/auth/oidc/callback` |
| Sign-out redirect URI | `https://apps.example.mil/suite/` |
| Initiate login URI, for a dashboard tile | `https://apps.example.mil/suite/auth/oidc/configured-oidc` |
| Client authentication | `private_key_jwt` (RS256 or ES256) |
| Public key (JWKS) URL | `https://apps.example.mil/suite/auth/oidc/configured-oidc/jwks` |
| Scopes | `openid profile email`, plus whatever carries groups |
| Claims Papillon reads | A unique, stable username (see below), given name, family name, email, and optionally groups |
| Provisioning | SCIM 2.0 at `https://apps.example.mil/suite/scim/v2`, bearer token, `userName eq` filters, PATCH |
| SAML, if OIDC isn't offered | Metadata at `https://apps.example.mil/suite/auth/saml/metadata`. With an SP certificate, requests are signed and assertions can be encrypted; set `requireEncryption` to refuse plaintext ones |

`configured-oidc` is the provider set with the `sso.oidc.*` settings. A provider added in the admin console has its own ID instead, shown in its address.

**The username.** Ask which claim carries the identifier your system should use. That is often the DoD ID number (EDIPI) or a user principal name. Set `sso.oidc.username-claim` to that claim. Papillon usernames can contain letters, numbers and `. _ - @ +`, up to 100 characters, and must stay the same for a person. Use the same identifier as SCIM's `userName`, so provisioning and sign-in meet on one account.

### 2. Make a key pair

```sh
openssl ecparam -name prime256v1 -genkey -noout | openssl pkcs8 -topk8 -nocrypt -out papillon-oidc.pem
```

Papillon takes an RSA key (signed with RS256) or an EC P-256 key (ES256), unencrypted, in PEM. Keep it in your secret store. Papillon publishes only the public half, at the JWKS URL above. The key ID is the key's RFC 7638 thumbprint, so the IdP can register the URL or a copy of the key. To rotate, give the IdP the new public key first, then change the secret and restart the nodes.

### 3. Configure Papillon

With Helm, layer [daf-icam.yaml](../deploy/helm/examples/daf-icam.yaml)
after the environment values. Create Secret `papillon-oidc` with key
`oidc-client-secret` from the PEM and ConfigMap `dod-roots` with key
`dod-roots.pem`. Replace the example notice and onboarding values before use.

In Kubernetes, put these in the ConfigMap, or the chart's environment values (see [KUBERNETES.md](KUBERNETES.md)), and the private key in the Secret as `oidc-client-secret`. Settings that span several lines, the key and the notice, must be environment variables, mounted files (`PAPILLON_SSO_OIDC_CLIENT_SECRET_FILE`) or, for the notice, Admin → Settings: a properties file holds one line per setting.

```yaml
PAPILLON_SERVER_URL: https://apps.example.mil
PAPILLON_SSO_OIDC_ISSUER: https://idp.example.mil/oauth2/default   # from the onboarding team
PAPILLON_SSO_OIDC_CLIENT_ID: "0oa..."
PAPILLON_SSO_OIDC_CLIENT_AUTH: private_key_jwt
PAPILLON_SSO_OIDC_NAME: Sign in with CAC
PAPILLON_SSO_OIDC_USERNAME_CLAIM: edipi        # whichever claim they name
PAPILLON_SSO_OIDC_GROUPS_CLAIM: groups
PAPILLON_SSO_OIDC_ADMIN_GROUPS: "App-Papillon-Admins"
PAPILLON_SSO_OIDC_DESIGNER_GROUPS: "App-Papillon-Designers"
PAPILLON_SSO_OIDC_CREATE_USERS: "false"        # accounts come from SCIM only
PAPILLON_SSO_OIDC_REQUIRED_AUTH: "sc,hwk"      # the values your IdP sends for a CAC sign-in
PAPILLON_LOGIN_PASSWORDS: "false"
PAPILLON_SESSION_IDLE_MINUTES: "15"            # what your authorization requires
PAPILLON_SESSION_ADMIN_IDLE_MINUTES: "10"
PAPILLON_SSO_OIDC_CA_FILE: /etc/papillon/ca/dod-roots.pem   # only if the IdP uses DoD PKI certificates
```

With Ansible, the same settings go in the inventory's `papillon_settings`, and the private key in `papillon_secrets` as `sso.oidc.client-secret` (see [Other settings](ANSIBLE.md#other-settings)).

Every node reads these when it starts, and the admin console shows the provider as *Set in configuration*. `PAPILLON_SSO_OIDC_CREATE_USERS: "false"` means only provisioned accounts can sign in, so the IGA decides who has access.

**Requiring the CAC.** The IdP's sign-in policy decides how people authenticate. To make Papillon check it too, set `sso.oidc.required-auth` to the methods it must see: the ID token's `acr` must be one of them, or its `amr` must list one. RFC 8176 defines `sc` (smart card) and `hwk` (hardware-secured key), and IdPs may send their own values, so ask the onboarding team which ones a CAC sign-in produces. `sso.oidc.acr-values` asks the IdP for an authentication context, such as a smart card policy, when it supports that. A sign-in that doesn't meet it is refused and recorded in the audit log.

**Services.** Register each service with the IdP as its own client, and give its access tokens an audience of their own, such as `papillon-api`, never Papillon's client ID. Set `sso.oidc.api-audience` to it, `sso.oidc.api-user-claim` to the claim that names the client (`sub`, `cid`, `azp` or `client_id`, depending on the IdP), and `sso.oidc.api-group` to a Papillon group. Create a Papillon account named after each client, give it only the groups it needs, and add it to that group. Papillon checks each token's signature, issuer, audience and expiry against the IdP's published keys, and accepts only accounts in the group, so a person's token can't stand in for a service.

### 4. Keep a way in

Create one administrator with a strong password and two-step sign-in, outside every authentication group. They can always use `/suite/?signin=native`, even with `login.passwords=false`. Store the password as your break-glass procedure says. Everyone else signs in with the CAC through the IdP.

### 5. The notice

Set the notice your authorizing official requires, such as the Standard Mandatory DoD Notice and Consent Banner, in Admin → Settings → `login.notice` or as `PAPILLON_LOGIN_NOTICE`. A blank line starts a new paragraph. The sign-in page shows it on every visit, and both password and single sign-on refuse to start until it's accepted. A change in the admin console reaches every node at once. Many enterprise IdPs show the banner too: agree with the onboarding team whether both should.

### 6. Provisioning

In Admin → Sign-in → SCIM, create a token for the IGA and give it the SCIM base URL. Papillon:

- creates people as users, with no password, so they can only sign in through the IdP;
- takes `name`, `emails`, `active`, and the enterprise extension's `department` and `manager` (the manager must already be provisioned);
- adds and removes members of groups, but never Papillon's own role groups and never deletes groups, which applications use;
- turns accounts off instead of deleting them, and ends their sessions at once;
- won't change administrators' and designers' details, or turn them back on: that stays with Papillon's administrators.

Department and manager feed **group membership rules**: for example, everyone whose Department is `AFLCMC/HNI` joins a group that a record type's security or a process's assignment uses. That is how ICAM's attributes become access in Papillon, without anyone maintaining group lists by hand. Because they now grant access, map them only from authoritative sources that people can't change about themselves. Supervisors can also see their people's tasks, and a rule can target any group, so don't put rules on groups that grant administration.

### 7. Check it

1. In Admin → Sign-in, **Test** the provider. It reads the discovery document and the signing keys.
2. In another browser, accept the notice and sign in with a CAC. Check the account and its groups in Admin → Users.
3. Turn the account off in the IGA and check that the person is signed out.
4. Read `audit.csv` for the sign-in, the provisioning (`scim:<token name>`) and the deprovisioning.

## How we test it

There is no DAF IdP outside DoD networks, so `tests/sso.py` uses Keycloak in its place: sign-in with groups and roles, `private_key_jwt` with an EC key registered by its public JWK, a wrong key refused, the notice holding back single sign-on, SAML, and LDAP. The end-to-end tests act as the IGA against `/suite/scim/v2`, including the enterprise extension, and check that deprovisioning signs people out at once.

## Not supported yet

- **SAML**: sign-ins started at the IdP (unsolicited responses) and SAML logout. Use OpenID Connect where the IdP offers it.
- **A CAC presented to Papillon itself** (mutual TLS at the ingress): Papillon relies on the IdP for the CAC.
- **Whole-application FIPS validation** remains out of scope. The default build uses ring for TLS. Build with `cargo build --locked --release --features fips --bin papillon` or `podman build -f deploy/Containerfile.fips -t papillon-fips .` to select rustls with AWS-LC in FIPS mode for outbound HTTPS (including OIDC and S3), PostgreSQL, LDAP, SMTP and IMAP when using TLS. Startup checks the provider. FIPS mode requires the Extended Master Secret on TLS 1.2, so servers that offer neither TLS 1.3 nor EMS fail the handshake. This does not require TLS on plaintext connections or turn on certificate verification for database mode `require`. Use `verify`. Ring remains linked. Password hashing, stored secrets, tokens, SAML, external tools and inbound TLS are outside this feature. Use a validated ingress and verify the module version, platform and operating conditions against your deployment requirements.
- **Continuous access evaluation** and shared signals: a change in the IdP reaches Papillon at the next sign-in, or at once through SCIM.
