# Product names

Papillon is an independent project, not affiliated with or endorsed by Appian Corporation, which owns the Appian trademark ([license and notices](../README.md#license)). It uses its own names by default so a team opening Papillon Workbench (Designer) can tell which product it is using. Teams moving from Appian can choose familiar labels while they learn the tools.

The default names are plain words that say what each part does. **Artificer** is the one deliberate flourish. The industry column holds the names Appian uses for comparable features. They are offered only so people following Appian training can match what they see. A shared label does not imply affiliation, endorsement, identical features or package compatibility.

**Which mode?** Keep the default for production and for anyone new to low-code. Switch to industry names for a training environment where people follow Appian courses. The setting applies to every user, changes only labels and never rewrites data. A node configured with `PAPILLON_UI_TERMINOLOGY` overrides the console setting (see below).

| Key | Papillon (default) | Industry | Where it appears | Why not use the industry name by default? | Suggested alternatives |
|---|---|---|---|---|---|
| `designer` | Workbench | Designer | Home tab, workspace heading, settings, editing help and deployment advice | Names the whole workspace. The generic designer role stays unchanged. | Studio, Workspace |
| `processhq` | Observatory | Process HQ | Monitor → [process insights](OPERATIONS.md#process-insights) | Process HQ names a specific analytics product. | Insights, Compass |
| `healthcheck` | Checkup | Health Check | Admin console menu and risk report | Names a specific assessment. Ordinary server health checks keep their description. | Inspection, Lookout |
| `appPlanner` | Artificer | Composer | New Application → Describe it, Explore and [plan revision](AI.md#plan-an-application-with-the-artificer) | Composer names an application builder. | App Planner, Maker |
| `assistant` | Guide | AI Copilot | Expression and interface editor toolbar, draft and explanation dialogs | Copilot sounds like a particular assistant. | Helper, Scribe |
| `casesetup` | Case Kit | Case Management Studio | Home, navigation and site heading in the [case sample](CASES.md) | The industry name suggests a separate product. This is a sample site. | Case Setup, Case Desk |
| `aiSkill` | AI Ability | AI Skill | Build → New and the [prompt](AI.md) creation dialog | AI Skill names a specific object type in Appian. Papillon stores an integration. | AI Task, AI Prompt |
| `smartServices` | Auto Steps | Smart Services | Process model → Nodes and the workspace Plug-ins catalog | Names a family of automation steps in Appian. | Automations, Actions |
| `smartService` | Auto Step | Smart Service | Plug-in stand-in kinds, Admin console → Plug-ins → Add stand-in and unknown step warnings | Singular of the same category. Change both rows together. | Automation, Action |

The stored name of the case setup site is **Case Control Panel**. Only the original static display label of the bundled site changes on Home, in the navigation menu and on the site itself. An edited display name takes precedence. Papillon stores **AI Ability** objects as integrations. Imported Appian AI Skill objects still have the [same limits](COMPATIBILITY.md).

The README and these guides quote default names in prose or examples. In `docs/`, check AI, ARCHITECTURE, CASES, CLOUD, COMPATIBILITY, COMPLIANCE, COURSE-LABS, COURSES, EVALUATE, OPERATIONS, TERMS, TODO and TUTORIAL. The [rename tool](#rename-a-product) scans all Markdown guides, including new ones.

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

1. In [web/terms.js](../web/terms.js), edit only the `papillon` value in the product's row. Keep the JSON valid and leave the concept key and industry label alone. For the automation steps, rename the singular and plural separately.
2. Run `node --test tests/terms.test.mjs`. Expect the review table check to flag the old label until step 3. Resolve any other failure before continuing.
3. From the repository root, run `tools/rename_term.py old new`, quoting each name with spaces. Review the diff, then run `tools/rename_term.py old new --apply` with the same names. Repeat for each changed row. Run the Node test again. All checks should pass.
4. Rebuild the server with `cargo build --release` and the browser sample with `tools/build_site.sh`. Restart the server with the rebuilt binary and check both modes. Refresh screenshots that show the old label.

The tool updates the README, Markdown under `docs/` (including this table and links to headings) and text expectations under `tests/`. It matches whole names with exact capitalization. Check articles, plurals and unrelated uses of the same word in the diff. The tool also changes the plural of the AI integration label (AI Ability, AI Abilities).

When adding a product, use a concept key like `appPlanner` or `assistant`. Use `term('designer')` for the short label and `product('designer')` for the prefixed name. The server embeds the same table. Add a row above and a screen check in [tests/terms.py](../tests/terms.py) for both modes.
