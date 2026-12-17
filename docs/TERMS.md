# Product names

Papillon is an independent project. It uses its own names by default so a team opening Papillon Forge (Designer) can tell which product it is using. Teams moving from Appian can choose familiar labels while they learn the tools.

| Key | Papillon (default) | Industry | Where it appears |
|---|---|---|---|
| `designer` | Forge | Designer | Home tab, Papillon Forge heading, navigation, editing help and deployment advice |
| `processhq` | Orrery | Process HQ | Monitor → [process insights](OPERATIONS.md#process-insights) for volume, delays, routes, rework and assignments |
| `healthcheck` | Augury | Health Check | Admin console design and runtime risk report |
| `artificer` | Artificer | Composer | Describe an application in plain words, edit the plan, then build it ([AI.md](AI.md#plan-an-application-with-the-artificer)) |
| `familiar` | Familiar | AI Copilot | Draft an interface or expression and explain an expression in Forge |
| `casesetup` | Case Loom | Case Management Studio | Set up case types, fields, task blocks, workflows and routing in the [case management sample](CASES.md) |
| `aiSkill` | AI Spell | AI Skill | New menu for a [prompt with inputs and an answer](AI.md) |

These are functional equivalents. Case Loom is an ordinary site in the sample. Its stored object name is still **Case Control Panel**. Only the original static display label of the bundled site changes on Home, in the navigation menu and on the site itself. An edited display name takes precedence. An AI Spell is stored as a Papillon integration. Imported Appian AI Skill objects still have the [same limits](COMPATIBILITY.md).

## Change the names

1. As an administrator, open **Admin console → Settings**.
2. Find `ui.terminology`, choose **Change**, select `industry` or `papillon` and save.
3. Check the Home navigation. Other open tabs pick up the change on reload. **Restore default** removes the database choice.

The database setting reaches all nodes without a restart. A node with `PAPILLON_UI_TERMINOLOGY` or `ui.terminology` in its configuration uses that override until you change it and restart the node. The public startup request at `/suite/api/boot` returns only the terminology choice and system marking. The existing `/suite/api/marking` response is unchanged. The static sample introduction and offline `papillon check` use the default names.

## What stays the same

- Record, process model, interface, expression rule, integration, site and portal are ordinary terms. Designer is also a user role. The role, Designers group and permissions keep their names.
- News and feeds already use plain labels. Tempo occurs in compatibility identifiers such as `TempoFeed` and the `TEMPO` link target. SAIL identifies the source language in instructions to the AI provider. Neither is a product label in the interface.
- Monitor, Design Guidance, Data Model and the record tools keep plain names. Record types keep their ordinary name in both modes.
- URLs, API names, XML, package contents and audit identifiers such as `ai skill`, `Designer draft` and `Designer explanation` stay stable. Switching names does not rewrite user content or old logs.

## Rename a product

Edit one row in [web/terms.js](../web/terms.js). Keep the table valid JSON. Use `term('designer')` for the short label and `product('designer')` for the name with Papillon in front. The server embeds the same table, so rebuild the server and browser sample. Update this guide, other documentation and tests that check the visible wording.
