# Single sign-on and identity management

Papillon keeps its own passwords, and can also let people sign in through your organisation's identity provider:

- **OpenID Connect**: Microsoft Entra ID, Okta, Google Workspace, Keycloak, Auth0, Ping, Authentik and others.
- **SAML 2.0** with signed assertions.
- **LDAP**: Active Directory and OpenLDAP, when you can't use OpenID Connect.

You can set a provider up in two ways:

- **In the admin console**, under **Sign-in**. This is quickest for a trial, and the only way to add SAML providers, LDAP directories or more than one provider.
- **In configuration**, with the `sso.oidc.*` settings, as environment variables or in `custom.properties`. This is for deployments you script, such as Kubernetes or Ansible. Every node reads the settings when it starts. The admin console shows that provider, marked *Set in configuration*, and won't change it.

## Before you start

1. Put Papillon behind HTTPS, and set `server.url` to its public address, for example `https://apps.example.com`. Providers only send people back to an `https` address, except on `localhost`.
2. Keep one administrator who signs in with a password, as a way in when the provider is down or set up wrong. They can always use `/suite/?signin=native`, even when the password form is hidden. Keep them out of every authentication group.

## SAML 2.0

1. Install `xmlsec1` with the OpenSSL backend on each web node. The container includes it.
2. Import `https://apps.example.com/suite/auth/saml/metadata` at the IdP using your public host. This URL is also the SP entity ID. Set the POST consumer to `/suite/auth/saml/acs` on that host.
3. Redirect requests are unsigned by default. Always sign the assertion alone with RSA-SHA256, SHA-256 digests and exclusive canonicalization without comments or prefix lists. Use one bearer confirmation with recipient, expiry and request ID, and expiring conditions with one audience restriction. Keep clocks synchronized. Unsolicited responses and SAML logout are unsupported.
4. Under **Sign-in → Add SAML**, enter the IdP entity ID, Redirect URL and one trusted PEM signing certificate. Replace it here when the signing key changes. **Test** checks local setup. Use the sign-in button in a separate browser to verify the account and groups before enforcing access.
5. Leave the username attribute blank for NameID or specify an attribute name. The defaults for first name, last name and email are `givenName`, `sn` and `mail`. Use one attribute with multiple values for groups. When configured, a missing groups attribute counts as no groups.

### Signed requests and encrypted assertions

Under **Sign-in**, edit the SAML provider. Supply an RSA SP certificate and
its matching unencrypted PEM private key. The admin API accepts the public
certificate as `config.spCertificate` and the private key as the top-level
`secret`. Never put the private key in `config`. It is stored encrypted.
Leave the key blank on edits to retain it. Clear the certificate to disable
these features; that also deletes the stored key. Tick **Refuse assertions
that aren't encrypted** (`config.requireEncryption`) once the IdP encrypts,
so a misconfigured IdP can't fall back to sending attributes in the clear. Rotate both together and reimport metadata at the IdP.

Save first, then open **Service provider metadata** in the editor. The
`?provider=<id>` link selects this provider's signing and encryption
certificate without changing the entity ID. The shared URL lists all enabled
SAML certificates and reports signed requests only when every enabled SAML
provider signs. Papillon signs the encoded SAMLRequest, RelayState and
SigAlg parameters in that order with RSA-SHA256. Existing endpoint query
parameters remain outside the signature.

For confidentiality, configure the IdP to sign first and encrypt the entire
assertion to the SP certificate. Use one EncryptedAssertion with inline
EncryptedKey, RSA-OAEP and AES-GCM (128, 192 or 256 bits). Check the installed
xmlsec1 backend supports the selected algorithms. CBC and RSA v1.5 key
transport are unsupported. Signed plaintext assertions remain accepted.
After decryption the same pinned IdP signature and sign-in checks apply.
Provide a private writable temporary directory on each web node for xmlsec1.

## Register Papillon with your OpenID Connect provider

Register it as a **web application** (a confidential client) using the authorization code flow. Two addresses:

| What the provider asks for | Address |
|---|---|
| Redirect (callback) URI | `https://apps.example.com/suite/auth/oidc/callback` |
| Sign-out redirect URI, if it asks | `https://apps.example.com/suite/` |

Then note the **issuer**, the **client ID** and the **client secret**.

### Microsoft Entra ID

- Under **App registrations**, add a registration with a **Web** redirect URI.
- Create a client secret under **Certificates & secrets**.
- The issuer is `https://login.microsoftonline.com/<tenant ID>/v2.0`.
- For roles from groups, add a **groups claim** under **Token configuration**. Entra sends group **object IDs**, so use those IDs in `sso.oidc.admin-groups` and `sso.oidc.designer-groups`.
- `preferred_username` gives the sign-in name, such as `kim@example.com`.

A provider signs in to an existing account only when the account is its own, has no password, or is in the provider's sign-in group. The first time it claims an account with no password that has an email address, it must give the same address. An account in the provider's sign-in group is linked without this check.

The first OpenID Connect sign-in also links the account to the provider's issuer and subject (`sub`), which don't change when a username does. After that, someone else who gets the same username at the provider can't sign in to it, even through the sign-in group. If the provider really did move the person to a new subject, an administrator chooses **Unlink sign-in** under Users, which signs them out; the next sign-in links the account again. An access token a service sends to the APIs must name the same subject as the account it calls as. Changing the provider's issuer (a new host name or realm, or moving between Entra ID's v1 and v2 endpoints), or getting a new client ID from a provider that gives each client its own subjects, stops every linked person from signing in until each account is unlinked. Plan such a move. LDAP and SAML accounts are matched by username only.

### Okta

- Create an **OIDC Web Application** app integration.
- The issuer is your Okta domain, such as `https://example.okta.com`, or an authorization server's address, such as `https://example.okta.com/oauth2/default`.
- For roles, add a **groups claim**, named `groups`, with a filter that matches the groups Papillon should see.

### Google Workspace

- Create an **OAuth client ID** of type *Web application*.
- The issuer is `https://accounts.google.com`.
- Set `sso.oidc.username-claim=email`.
- Google sends no groups, so set roles in Papillon's admin console.

### Keycloak

- Create a confidential OpenID Connect client in your realm.
- The issuer is `https://<host>/realms/<realm>`.
- For groups, add a **Group Membership** mapper named `groups`, with *Full group path* off.
- Papillon's own tests run against Keycloak.

## Settings

As environment variables, `sso.oidc.client-id` becomes `PAPILLON_SSO_OIDC_CLIENT_ID`. `PAPILLON_SSO_OIDC_CLIENT_SECRET_FILE` reads the secret from a mounted file.

| Setting | Default | Use |
|---|---|---|
| `sso.oidc.issuer` | | The provider's issuer. Setting it turns single sign-on on |
| `sso.oidc.client-id` | | The client ID |
| `sso.oidc.client-secret` | | The client secret, or with `private_key_jwt` the private key. It's a secret, so it belongs in `passwords.properties` or a secret store |
| `sso.oidc.acr-values` | | Authentication context to ask for, sent as `acr_values` |
| `sso.oidc.required-auth` | | Methods the provider must confirm: the ID token's `acr` is one, or its `amr` lists one, such as `sc` or `hwk`. Other sign-ins are refused |
| `sso.oidc.api-audience` | | Accept the provider's access tokens with this audience on the APIs. Needs `api-group` |
| `sso.oidc.api-user-claim` | sub | The token claim that names the account |
| `sso.oidc.api-group` | | Papillon group, by name, of the accounts that may use tokens |
| `sso.oidc.client-auth` | client_secret | `private_key_jwt` signs in to the provider with a private key instead of a shared secret (see below) |
| `sso.oidc.name` | Single sign-on | What the sign-in button says |
| `sso.oidc.scopes` | openid profile email | Scopes to ask for. Some providers need `groups` added |
| `sso.oidc.username-claim` | preferred_username | The claim matched to Papillon usernames. Use a claim people can't change themselves (in Keycloak, turn off editing usernames) |
| `sso.oidc.groups-claim` | | The claim that lists a person's groups |
| `sso.oidc.create-users` | true | Create an account the first time someone signs in |
| `sso.oidc.admin-groups` | | Provider groups whose members are administrators |
| `sso.oidc.designer-groups` | | Provider groups whose members are designers |
| `sso.oidc.managed-groups` | | Papillon groups, by name, kept in step with the provider's groups |
| `sso.oidc.auth-group` | | A Papillon group, by name, whose members may only sign in this way |
| `login.passwords` | true | `false` hides the password form, leaving the single sign-on button |
| `login.notice` | | A notice everyone must accept before signing in. Also in Admin → Settings |

Lists are separated by commas. Papillon won't start if a setting names a Papillon group that doesn't exist, so a mistake can't quietly leave a rule off. Import the application with that group first, or create the group.

A Kubernetes example:

```yaml
# In the ConfigMap
PAPILLON_SSO_OIDC_ISSUER: https://login.microsoftonline.com/TENANT-ID/v2.0
PAPILLON_SSO_OIDC_CLIENT_ID: 00000000-0000-0000-0000-000000000000
PAPILLON_SSO_OIDC_NAME: Example login
PAPILLON_SSO_OIDC_GROUPS_CLAIM: groups
PAPILLON_SSO_OIDC_ADMIN_GROUPS: 11111111-1111-1111-1111-111111111111
PAPILLON_SSO_OIDC_DESIGNER_GROUPS: 22222222-2222-2222-2222-222222222222
PAPILLON_LOGIN_PASSWORDS: "false"
```

```sh
kubectl -n papillon create secret generic papillon ... --from-literal=oidc-client-secret=...
```

`deploy/kubernetes.yaml` already reads `oidc-client-secret` from the secret when it's there.

## A private key instead of a client secret

With `private_key_jwt`, Papillon has no shared secret with the provider. It proves who it is with a short assertion signed by its own private key, and the provider checks it with the public key. Okta, Entra ID (as a certificate), Keycloak, Ping and others support it, and some government providers require it.

1. Make a key: `openssl ecparam -name prime256v1 -genkey -noout | openssl pkcs8 -topk8 -nocrypt -out papillon-oidc.pem`. An RSA key of 2048 bits or more works too.
2. In the admin console, choose **Client authentication → Private key** and paste the key. In configuration, set `sso.oidc.client-auth=private_key_jwt`, mount the key file and set `PAPILLON_SSO_OIDC_CLIENT_SECRET_FILE` to its path, or put the whole key in the `PAPILLON_SSO_OIDC_CLIENT_SECRET` environment variable. A properties file can't hold it, since each setting there is one line.
3. Give the provider the public key. Papillon publishes it at `/suite/auth/oidc/<provider ID>/jwks` (`configured-oidc` for the provider set in configuration). The key ID is the key's standard (RFC 7638) thumbprint.

To change the key, add the new public key at the provider first, then replace the private key in Papillon.

## A notice before signing in

`login.notice` shows a notice on the sign-in page that people must accept before they can sign in, such as a system use notice. A blank line starts a new paragraph. `login.notice-title` and `login.notice-button` set its heading and button. Both the password form and single sign-on refuse to start until it's accepted. Set them in Admin → Settings, where a change reaches every node at once, or as environment variables such as `PAPILLON_LOGIN_NOTICE`, which can hold several lines. A properties file holds only one line per setting.

## Services with access tokens

Services can call Papillon's Web APIs with an access token from your provider, such as one from the client credentials grant, instead of a Papillon API key. In the provider's settings, under **Services with access tokens**, or with `sso.oidc.api-audience`, `sso.oidc.api-user-claim` and `sso.oidc.api-group`:

1. Give the tokens an audience of their own at the provider, such as `papillon-api`. It must differ from the client ID, so a sign-in's ID token can't call the APIs.
2. Choose the claim that names the Papillon account: `sub` by default. For client credentials, `azp`, `cid` or `client_id` usually hold the client's ID.
3. Create an account for each service, named as that claim says, and put it in the group you choose. Only members of that group can use tokens.

Send the token as `Authorization: Bearer <token>`. Papillon checks its signature with the provider's published keys, its issuer, audience and expiry. A Papillon API key in the same header still works.

## Signing in from the provider's dashboard

Okta, Entra ID and others can show Papillon as a tile. Set the tile's sign-in address (Okta calls it *Initiate login URI*) to `https://apps.example.com/suite/auth/oidc/<provider ID>`. Papillon starts the sign-in itself, so it's as safe as the button on the sign-in page. With a notice set, the tile opens the sign-in page with the notice first.

## Who can do what

Every Papillon account has a **role**:

- **users** use applications;
- **designers** also build them;
- **administrators** also run Papillon.

With admin or designer groups set, each sign-in sets the role from the provider's groups. Without them, roles are set by hand in the admin console.

Papillon never demotes the last active administrator this way. It notes the attempt in the audit log instead. Every role change is in the audit log, with the provider that caused it.

**Groups.** Applications give access to Papillon groups, such as *EQ Approvers*. A provider can keep these in step with its own groups when they share a name: these are the *managed groups*. Papillon only changes the groups you list, and never removes members that were added by hand to any other group.

**Authentication groups.** Members of a provider's authentication group can only sign in through that provider. Without one, a provider vouches for anyone whose username matches, including administrators who have a password.

### Accounts that already exist

A provider signs someone in to an existing Papillon account with the same username only when the account is its own: one it created, one with no password (made by provisioning, or by an administrator for single sign-on), or one in the provider's sign-in group (`auth-group`). An account that signs in with a password is refused, so a provider that lets people choose their username can't be used to take over `admin` or anyone else.

To move password accounts over to single sign-on, set a sign-in group and put them in it. Only people added to that group directly count: not members of groups inside it, and not people a membership rule matches (department, username or supervisor). That way a change to someone's profile never changes how they sign in.

## Provisioning with SCIM

Single sign-on decides who can sign in. **Provisioning** keeps accounts themselves in step: your identity provider creates accounts before people first sign in, updates their names and email, turns accounts off when people leave, and keeps group membership in step. Entra ID, Okta, OneLogin, JumpCloud and others do this with SCIM 2.0.

1. In the admin console, under **Sign-in > Provisioning**, choose **New token**. Copy the token: it's shown once.
2. In your provider, set up SCIM provisioning for the Papillon application:
   - the **tenant URL** (or base URL) is `https://apps.example.com/suite/scim/v2`;
   - the **secret token** (bearer token) is the token you copied.
3. Map the provider's username to `userName`. Optionally map the department and manager to the enterprise extension's `department` and `manager`: they become the account's Department and Supervisor, which group membership rules use. A manager who isn't provisioned yet, is turned off, or would make a loop is left out. A full replacement (PUT) without the extension leaves both as they were. Supervisors can see their people's tasks, and rules give whatever their groups give, so map these only from a source people can't edit themselves. It must match what single sign-on gives as the username claim, usually the same value.
4. Assign the people and groups who should have Papillon.

What Papillon does with it:

- **Accounts it creates are users.** Roles come from single sign-on groups or the admin console, never from provisioning.
- **Accounts are turned off, not deleted,** so their work and the audit trail keep their names. Turning an account off signs it out everywhere at once.
- **The last active administrator can't be turned off** this way. Designers and administrators can be turned off, but only an administrator can turn them back on or change their details.
- **Groups it pushes** are matched to Papillon groups by name, or created if missing. Papillon's own role groups are out of its reach, and it never deletes groups, because applications use them.
- **Usernames can't be changed** through it.
- Everything it does is in the audit log as `scim:<token name>`.

A provisioning token can't sign in, build or administer. But adding people to groups gives them whatever those groups give in applications, so keep it as safe as an administrator's password. Revoke it under **Provisioning** if it leaks.

## When people leave

- With provisioning, the provider turns their account off, which also signs them out at once.
- Without it, accounts made by a provider stop working when the provider stops letting that person sign in.
- Their Papillon session ends at the latest after `session.idle-minutes` without use, and after `session.hours` in any case.
- To end it at once, turn the account off under **Users** in the admin console. That also signs them out everywhere.
- Signing out of Papillon also signs out at the provider, when the provider offers that.

## Checking it works

- **Test** next to a provider in the admin console reads its discovery document and keys.
- Sign-in failures are shown on the sign-in page, and written to `logs/audit.csv` and the server log.
- `tests/sso.py` runs everything here against Keycloak and OpenLDAP in containers.
