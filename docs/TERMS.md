# Product names

Papillon is an independent project, not affiliated with or endorsed by Appian Corporation, which owns the Appian trademark ([license and notices](../README.md#license)). It uses its own names by default so a team opening Papillon Forge (Designer) can tell which product it is using. Teams moving from Appian can choose familiar labels while they learn the tools.

The default names below are proposals for review. The industry column holds the names Appian uses for comparable features. They are offered only so people following Appian training can match what they see. A shared label does not imply affiliation, endorsement, identical features or package compatibility.

**Which mode?** Keep the default for production and for anyone new to low-code. Switch to industry names for a training environment where people follow Appian courses. The setting applies to every user, changes only labels and never rewrites data. A node configured with `PAPILLON_UI_TERMINOLOGY` overrides the console setting (see below).

| Key | Papillon (default) | Industry | Where it appears | Why not use the industry name by default? | Suggested alternatives |
|---|---|---|---|---|---|
| `designer` | Forge | Designer | Home tab, workspace heading, settings, editing help and deployment advice | Names the whole workspace. The generic designer role stays unchanged. | Workshop, Foundry |
| `processhq` | Orrery | Process HQ | Monitor → [process insights](OPERATIONS.md#process-insights) | Process HQ names a specific analytics product. | Astrolabe, Compass |
| `healthcheck` | Augury | Health Check | Admin console menu and risk report | Names a specific assessment. Ordinary server health checks keep their description. | Oracle, Lookout |
| `artificer` | Artificer | Composer | New Application → Describe it, Explore and [plan revision](AI.md#plan-an-application-with-the-artificer) | Composer names an application builder. | Architect, Maker |
| `familiar` | Familiar | AI Copilot | Expression and interface editor toolbar, draft and explanation dialogs | Copilot sounds like a particular assistant. | Scribe, Muse |
| `casesetup` | Case Loom | Case Management Studio | Home, navigation and site heading in the [case sample](CASES.md) | The industry name suggests a separate product. This is a sample site. | Case Atelier, Case Desk |
| `aiSkill` | AI Spell | AI Skill | Build → New and the [prompt](AI.md) creation dialog | AI Skill names a specific object type in Appian. Papillon stores an integration. | AI Charm, AI Rune |
| `smartServices` | Rites | Smart Services | Process model → Nodes and the workspace Plug-ins catalog | Names a family of automation steps in Appian. | Invocations, Actions |
| `smartService` | Rite | Smart Service | Plug-in stand-in kinds, Admin console → Plug-ins → Add stand-in and unknown step warnings | Singular of the same category. Change both rows together. | Invocation, Action |

The stored name of the case setup site is **Case Control Panel**. Only the original static display label of the bundled site changes on Home, in the navigation menu and on the site itself. An edited display name takes precedence. An AI Spell is stored as a Papillon integration. Imported Appian AI Skill objects still have the [same limits](COMPATIBILITY.md).

## Change the names

1. As an administrator, open **Admin console → Settings**.
2. Find `ui.terminology`, choose **Change**, select `industry` or `papillon` and save.
3. Check the Home navigation. Other open tabs pick up the change on reload. **Restore default** removes the database choice.

The database setting reaches all nodes without a restart. A node with `PAPILLON_UI_TERMINOLOGY` or `ui.terminology` in its configuration uses that override until you change it and restart the node. The public startup request at `/suite/api/boot` returns only the terminology choice and system marking. The existing `/suite/api/marking` response is unchanged. The static sample introduction and offline `papillon check` use the default names.

## What stays the same

- Record, process model, interface, expression rule, integration, site and portal are ordinary terms. Designer is also a user role. The role, Designers group and permissions keep their names.
- The interface editor has no separate Interface Designer heading. Sites and portals describe what people build. The Plug-ins catalog lists installed capabilities. AppMarket in the [compatibility guide](COMPATIBILITY.md) identifies the source of plug-in conventions.
- Data Fabric, Records-centric, Appian RPA, Process Mining, Appian Portals, Self-Service Analytics and Appian Copilot are not separate Papillon labels. References to imported automation or mining objects describe package support.
- News and feeds already use plain labels. Tempo occurs in compatibility identifiers such as `TempoFeed` and the `TEMPO` link target. SAIL identifies the source language in instructions to the AI provider. Neither is a product label in the interface.
- Monitor, Design Guidance, Data Model and the record tools keep plain names. Record types keep their ordinary name in both modes.
- URLs, API names, XML, package contents and audit identifiers such as `ai skill`, `Designer draft` and `Designer explanation` stay stable. Switching names does not rewrite user content or old logs.

## Rename a product

Edit the relevant rows in [web/terms.js](../web/terms.js). Keep the table valid JSON. Use `term('designer')` for the short label and `product('designer')` for the name with Papillon in front. The server embeds the same table, so rebuild the server and browser sample. Update this guide and any walkthroughs that quote labels. The Node test compares this table with the module. The browser test switches the setting and visits a screen for every key. Add a page check for each new key.
