# Compatibility with Appian

Use `papillon check app.zip --json` before deployment. Each entry under `gaps` names the object, describes the unsupported feature in `message` and suggests a replacement in `advice`. Deployment inspection includes the suggestion in the warning.

## What has and hasn't been checked

| Claim | Evidence |
|---|---|
| Papillon reads real exports | 756 objects from 11 public repositories parse. No unreadable ones |
| Real applications import | 11 packages from 9 public repositories, versions 7.11 to 26.6, import with no failed objects. Three hand-made test fixtures, which aren't real exports, don't |
| Unchanged objects export byte for byte | Tested on the sample application, and by parsing every public process model |
| Deployment API calls match | Tested against Appian's documentation, not against Appian |
| **Appian accepts our exports** | **Unknown.** Nobody has tried. Inspect before importing |
| **Expressions give the same results** | Tested against documented examples only |

Survey of those packages with every input left blank, in an environment with no network:

| | Runs | Needs an object that wasn't published | Stops for another reason |
|---|---|---|---|
| 132 interfaces | 59 | 55 | 18 |
| 129 rules | 67 | 36 | 26 |

"Another reason" is mostly blank inputs that the rule can't handle and third-party plug-ins. The rest are in [TODO.md](TODO.md). The public applications belong to other people, so they aren't in this repository. Point `PAPILLON_CORPUS` at a folder of your own exports to repeat the parsing test.

## Workbench saves

These are Papillon server responses to **New**, tested with [small made-up objects](../tests/save_errors.py). The script prints the status and message for each request. The browser can catch mistakes before it sends them. Package imports use their own checks.

| Kind | Space in name | Digit first | Same name again | 300-character name |
|---|---|---|---|---|
| Constant, rule, interface, decision, integration | 400 | Saves | 400 | Saves |
| Data type | 400 | 400 | 400 | 400, limit 100 |
| Record type | Saves | Saves | 400 | Saves with a shorter database table name |
| Group, site, web API | Saves | Saves | 400 | Saves |
| Portal | Saves | Saves | 400 | Saves with a shorter web address |
| Connected system, process model, folder, document | Saves | Saves | Saves | Saves |

An empty name returns 400 except on document upload, which uses the file name without its extension. If the suggested database table name exceeds 63 characters or the portal web address exceeds 60, change that field and keep the display name. Both errors return 400.

A missing application, folder, connected system or record source rule returns 404 and identifies what to choose again. A missing group type or member returns 400. An edit with a number in the Name field returns 400 and leaves the version unchanged. A successful save doesn't guarantee that an expression will run. For example, an unresolved rule name or text in an Integer constant can still save.

## How packages are handled

An application import keeps the UTF-8 plug-in inventory in `META-INF/plugins.txt` for a later application export. It does not install the plug-ins. The list belongs to the whole package, so applications imported together share it. A remote AI skill keeps its original wrapper and payload and appears as an AI skill in Workbench. Configure a local replacement to run it. A portal without pages needs a page, service account and publication before visitors can use it. Saving an unchanged portal, data store or custom data type preserves the imported XML. Changing its structure may regenerate it and lose unsupported settings.

Papillon keeps the original XML. To check an edit, compare the uncompressed files by path against an export made immediately after import with the same settings. The ZIP writer chooses its own entry order and generates a manifest and export log. Import customizations can change table mappings and constants.

Workbench keeps untouched list entries in place when adding record fields and actions. When you rename, move or change a custom data type field, its XSD attributes, annotations and column constraints stay with it. Workbench updates the field type, multiplicity and key markers when those settings change. Review imported constraints after changing a field’s type. Papillon does not check whether every retained constraint still applies.

Data store entities keep their mappings by UUID. Portal pages keep their settings when renamed or moved, including when their addresses change. Removing a field, entity or page removes its settings too. A new row starts fresh even if you reuse a deleted name or page address. The portal XML format is Papillon’s own.

The server adds missing columns for published entities during the save. It does not rename columns or migrate values. Include the store when deploying a changed type to a new database.

Decision edits keep imported settings on surviving columns, rows and cells, including restrictions, input declarations and output metadata. A duplicated row gets new identifiers. The decision cache key changes with the definition. Deleting a row or column removes its settings.

Adding, moving and removing gateway conditions keeps the labels and imported settings on the remaining conditions. Workbench tracks identical conditions separately. With older drafts that lack that information, matching by expression and destination can be ambiguous. Inserting a step on a chained flow chains both segments. Check changed XSD fields before deployment. These checks cover reimport into Papillon. Compatibility with an Appian installation is untested.

In the Workbench group editor, an administrator can choose **Add subgroup to package** or **Remove subgroup from package** and save. Adding grants membership here and on import. Include both groups at the destination. Removing clears the direct membership here and omits the subgroup from future exports. A separate parent relationship still applies. Imports add members without revoking earlier grants. To revoke an existing grant elsewhere, remove it in that environment too. Direct assignments in New Group or the Admin console stay local.

| Object | Import, export | Runs | Edit in Papillon Workbench (Designer) |
|---|---|---|---|
| Interface, expression rule, constant | yes | yes | yes |
| Record type (database) | yes | yes | yes |
| Record type (live expression rule) | yes | read only | partly |
| Record type (service or batch sync) | yes | no | partly |
| Process model | yes | common steps | yes |
| Site, Web API | yes | yes | yes |
| Group, folder, document, application | yes | yes | yes |
| Data type | yes | yes | create and edit fields |
| Data store | yes | yes | yes: entities, publishing makes tables, constants for entities |
| Connected system, integration | yes | HTTP only | HTTP including multipart/form-data (Papillon parts format) |
| Decision | yes | yes | yes |
| Report | yes | in sites, on Home and at /suite/reports/<address> | yes |
| Translation set | provisional XML | yes | yes |
| Feed | yes | yes: Post event and Post comment steps, people’s posts, record tags and Home mentions | yes |
| Portal | Papillon's own format | yes, [public pages, navigation and typed URL inputs](OPERATIONS.md#build-a-public-website) run as a service account | yes |
| AI skill | yes | no | no |

**Plug-in stand-ins.** Papillon doesn't run Java plug-ins directly. Under **Admin console > Plug-ins**, an administrator gives a plug-in function an expression rule to run in its place, and a plug-in [Auto Step (Smart Service)](TERMS.md) a process model. The page lists the plug-ins that installed applications use without one. A function's inputs go to the rule's inputs in order, or by name. A step's inputs go to the model's process variables of the same names, the model must finish without waiting, and its variables become the step's results. Deployments and design guidance stop reporting a plug-in once it has a stand-in. This is Papillon's own design.

**AI skills.** Appian's AI skill objects in a package are kept, not run. Papillon's own [AI Abilities](AI.md) cover the prompt builder's job: instructions and a prompt with inputs, a text or field answer, token counts and the model, called from a process's Call Integration step or a saveInto, like Appian's Execute Generative AI Skill smart service. The service is the administrator's choice: Anthropic, Amazon Bedrock or a self-hosted model.

**Built-in AppMarket functions and steps.** These are independent implementations. Names and argument conventions vary across plug-in versions. Each entry below is written from how apps call it, not checked against the plug-in.

| Family | Calls supported | Verification |
|---|---|---|
| [People Functions](https://appmarket.appian.com/listings/people-functions) | `getgroupbyname`, `getgroupnames`, `getusersingroup`, `getgroupmembers`, `getmembergroups`, `getparentsofgroups`, `getgroupsformemberuser`, `getgroupsforuser`, `doesgroupexist`, `isuseractive`, `isusersystemadministrator` | written from how apps call it, not checked against the plug-in |
| [Content Tools](https://appmarket.appian.com/listings/content-tools) | `readtextfromfile`, `getdocumentsfromfolder`, `getdocumentinternalidsfromfolder`, `getsubfoldersfromfolder`, `finddocumentsbyname`, `findfoldersbyname` | written from how apps call it, not checked against the plug-in |
| [Excel Tools](https://appmarket.appian.com/listings/excel-tools) | `getexcelsheetnames`, `getexcelsheetcount`, `readexcelcellbyname`, both sheet readers below, Import CSV to Database, Import Excel to Database, Merge Excel Documents | written from how apps call it, not checked against the plug-in |
| [Personalization Utilities](https://appmarket.appian.com/listings/personalizationutilities) | `getusersby`, `getactiveusersby`, `getdeactivatedusersby`, `usersearch`, `getuserbyemail`, `isusernameavailablefornewaccount`, Deactivate Users, Reactivate Users | written from how apps call it, not checked against the plug-in |
| Text utilities | `reversestring`, `striphtml` | written from how apps call it, not checked against the plug-in |
| JSON utilities | `tojson`, `fromjson`, `validatejson`, `isvalidjson`, `jsonpath`, `jsonpathifexists` | written from how apps call it, not checked against the plug-in |
| [Base64 Expressions](https://appmarket.appian.com/listings/base64-expressions) | `documenttobase64`, `encodebase64document`, `encodebase64string`, `decodebase64string`, `encodebase64`, `decodebase64`, `base64encode`, `base64decode`, `decodehexstring`, `hex2base64` | written from how apps call it, not checked against the plug-in |
| Hash utilities | `hashdocument`, `sha256`, `sha512`, `hashvalue(text, algorithm)` with SHA-256 (default) or SHA-512; Papillon's own `hmacsha256(text, key, encoding)` and `hmacsha512` for checking webhook signatures (hex, or `encoding: "base64"`) | written from how apps call it, not checked against the plug-in |

Document functions require download access and accept up to 16 MiB. `readtextfromfile(document)` reads UTF-8, or UTF-16 when the file starts with a byte order mark, and strips that mark. `documenttobase64(document)` and `encodebase64document(document)` encode the original bytes. `hashdocument(document, algorithm)` hashes those bytes with SHA-256 by default or SHA-512. `getexcelsheetnames(excelDocument)` lists XLSX sheets in workbook order, including hidden sheets. `getexcelsheetcount(excelDocument)` counts them.

Group membership uses the native group functions. Pass true as the second argument to get only direct members. `getparentsofgroups` lists direct containing groups. To search a folder and its descendants, use `finddocumentsbyname(ri!folder, "invoice", true)`. Matching ignores case and accepts partial names. Listings accept a folder and an optional recursive flag (default false). Searches visit up to 10,000 entries. Package objects use Viewer access, runtime folders use the owner check and individual documents use download permissions. Internal IDs are Papillon document IDs.

**Group types** list attributes, such as a region's Manager. Administrators make them under New → Group Type, set a group's type and attribute values on the group's page, and read them with `getgroupattribute(group, "Manager")`, which returns the value as text, or null. In the XML, a group type keeps `<attributes><attribute><name>…</name><type>…</type></attribute></attributes>` and a group keeps `<groupTypeUuid>` and `<attributes><attribute><name>…</name><value>…</value></attribute></attributes>`. This layout is our assumption, not checked against an Appian export yet. A package from Appian that lays them out differently still imports, but its attributes aren't read.

Use `getusersby("email", "@example.org", 2)` or `usersearch({"username", "department"}, {1, 2}, {"ana", "Support"})`. Each field must match. Operator 1 tests equality and 2 tests for a substring. Fields are username, firstName, lastName, email and department. Results stop at 1,000 people. The account steps take Users and require an administrator running an administrator-saved model. They refuse administrator targets.

JSON validation checks syntax only. JSONPath returns JSON text with the same limits as a!jsonPath. The third argument to jsonpathifexists is the fallback for no match. Text encoding is UTF-8. Digests are lowercase hexadecimal.

**Excel Tools steps.** `readexcelcellbyname(ri!book, "Total")` resolves a single-cell workbook name. A1 addresses work too, as in `readexcelcellbyname(ri!book, "B3", "Sales")`.

Import CSV to DB and Import Excel to DB (also ImportCSVtoDB and ImportExceltoDB) accept Document and a RecordType or DataStoreEntity. To choose an appdata TableName directly, use an administrator-saved model running as an administrator. Unmapped tables must meet Workbench’s table import requirements. SheetNumber and StartRow count from zero. The first remaining row supplies column names unless Columns gives them explicitly. Imports check numbers, booleans and dates before inserting and report the row and column of a bad value. Parentheses mean a negative amount. Workbook numbers round to 15 significant digits, preserving exact whole-number keys. Boolean fields accept true/false, yes/no and 1/0. Excel serial dates and times use the workbook’s 1900 or 1904 calendar. Blank typed cells become null. History and recalculation still run. A duplicate key or bad row rolls back the batch. For Excel cells imported into text columns, dates are stored as displayed and numbers keep the leading zeros of formats such as `00000`. Rounding, thousands separators, percentages and units would lose digits or change a key, so those cells store the number itself. Numeric and date destinations use the stored number or serial, preserving precision and avoiding double scaling. External data sources are unsupported.

**CSV from Excel.** Use Save As → CSV UTF-8. Marked UTF-16 also works. An unmarked legacy file cannot reliably identify its code page. For a known Windows-1252 source, set the CSV import step’s optional Encoding input to `"Windows-1252"`. Otherwise reopen the original with its correct encoding and save as CSV UTF-8 before importing, reading or previewing. Invalid Unicode, undefined Windows-1252 bytes and conflicting byte order marks give errors.

The sheet preview, `readexcelsheet`, `readexcelsheetpaging` and CSV import accept comma, semicolon or tab separators. The first record selects the separator outside quoted fields. An Excel `sep=;` line (also comma or tab) overrides detection and does not count as a row. Quote fields containing the separator, quotes or newlines and double any embedded quotes. CSV and TSV readers use sheet zero and return text, so `12,50` stays `12,50`. The plain text reader keeps the original punctuation.

Only numeric import columns convert decimal commas. For example, `12,50` and `1.234,50` become 12.5 and 1234.5. A lone comma before three digits can be ambiguous, as can a dot in semicolon or tab files. An ambiguous value such as `1,234` stops the whole batch. Save without thousands separators using a decimal point in comma-separated CSV, or import the XLSX file. Use at most 15 significant digits for decimal values. Write integer keys as plain digits for full 64-bit precision.

MergeExcelDocuments accepts Documents, optional Name and optional Folder. NewDocument and MergedDocument reference the same output. It combines 2–16 workbooks, at most 64 sheets, in input order. Duplicate sheet names get numeric suffixes. To fill a workbook, supply Template and a Data map. Papillon replaces `{{field}}` and `###field###` in the template’s shared and inline text cells. The template goes first and counts toward the limit. Documents may be omitted when using a template.

Merges and Excel template exports keep the first workbook’s theme, including its fonts. A template counts as the first workbook. When a later workbook has a different theme, Papillon converts its cell and conditional formatting colors to fixed RGB values, including tints, and uses explicit Latin font names for major and minor theme fonts. Theme colors can be sRGB or system colors with a saved RGB value. A workbook without a theme uses Office defaults. If a theme is broken or linked externally, the merge uses those defaults and adds a note to the preview.

Use trusted .xlsx files with the same date system. Merges and templates retain cell formatting, column widths, merged ranges and ordinary worksheet formulas. Direct references to renamed sheets follow the new name. Excel is asked to recalculate on opening. Papillon reads only cached results until then. External workbook references, structured table references and some link functions are refused. Standard worksheet conditional formatting, named ranges and data validation follow renamed sheets and workbook names. Local names keep their sheet scope. Rules and names with missing sheet references are omitted, including dependent names. The same formula restrictions apply inside these features. Macros, charts, extension-only rules and external relationships do not travel. Preview shows cached cell values and an omission notice for charts or dropped references. It does not apply conditional formatting or enforce validation. Source sheets are limited to 10,000 rows and 250,000 cells per sheet including gaps, and XML parsing limits apply. The system marking replaces source headers and footers. Hidden sheets stay hidden. Sheet protection doesn't travel.

**Component plug-ins.** On an installed server use [Admin console > Plug-ins](OPERATIONS.md#plug-ins) to upload a ZIP following the [component manifest format](https://docs.appian.com/suite/help/25.2/reference-manifest.html). Papillon supports the input-only, input-output and event categories. For an input-output parameter named rating, write `a!starRating(maximum: 5, ratingValue: local!stars, ratingSaveInto: local!stars)`. The component receives rating and maximum. Its call to `Appian.Component.saveValue("rating", 4)` runs the usual save expression. A parameter named value also accepts value and saveInto. Event parameters accept a save expression under their own name.

The bridge supports onNewValue, saveValue, setValidations, setHeight and getAllowedDomains (empty). Saves carry plain JSON up to 64 KiB. The frame reloads on redraw, so keep state in interface variables. The server checks validation reports from the frame on validated submissions. A client can falsify them, so use server-side validations for mandatory rules. Use bundled scripts and styles with quoted relative paths, data images and no external dependencies. Multiple versions of one rule in a ZIP, remote services, modules with relative imports, localization bundles and the full SDK are unsupported. The [test fixture](../tests/stars) is Papillon’s own. No Appian component was used for verification.

Regular expression functions include `regexmatch`, `regexfirstmatch`, `regexallmatches`, `regexreplaceall`, `regexreplacefirst` and `regexsplit` from the Regular Expression Functions plug-in. Use `regexsplit(pattern, text, flags)` to keep empty fields, including the last one. `regexreplacefirst(pattern, text, replacement, flags)` accepts capture references like $1. Each input text, replacement template and result is limited to 10,000,000 UTF-8 bytes. Flags are optional. Patterns use Java's syntax, including lookahead and back-references. A pattern that backtracks too much stops with an error. Each search counts toward the expression's work limit, so one expression can find, split on or replace about 100,000 matches in all. Flags are `i`, `m`, `s` and `x`, or `true` to ignore case. These were written from how applications call them, not checked against the plug-in.

**Excel readers.** Upload an .xlsx file or use a readable Document constant. Save password-protected workbooks without an opening password and convert old .xls files to .xlsx before uploading. `readexcelsheet(excelDocument: ri!book, sheetNumber: 0, startRow: 1).result` skips the first row. Sheets and startRow count from zero. A sheet name also works. Each row contains a `values` list of text with nulls for missing cells. The unpaged result includes `success: true`. Invalid input raises an expression error.

Use `readexcelsheetpaging(ri!book, 0, a!pagingInfo(1, 100))` for a data subset with `.data` and `.totalCount`. Paging starts at one and follows worksheet order. Both functions accept optional numberOfColumns (zero detects width), password (empty only) and stopReadingAtFirstBlankRow (default false). The sheet readers and `readexcelcellbyname` display numeric cells and cached formula results using common [Excel number formats](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.spreadsheet.numberingformat). Both the 1900 and 1904 calendars work. Dates use English names and built-in format 14 uses US `m/d/yyyy`. Numbers round to 15 significant digits first, as Excel shows them. An unreadable style sheet leaves stored text. Fixed decimals, comma grouping and percentages work, including custom formats like `0.0%`. Simple currency symbols, quoted units and positive, negative and zero number sections work. Unknown styles and conditional patterns fall back to the stored text. Papillon never evaluates formulas.

For the previous raw values, pass a final positional `true` (a Papillon extension). Use `readexcelsheet(ri!book, 0, 0, 0, "", false, true)`, `readexcelsheetpaging(ri!book, 0, a!pagingInfo(1, 100), 0, "", false, true)` or `readexcelcellbyname(ri!book, "A1", 0, true)`. This changes what existing apps receive for styled numeric cells: they used to get raw numbers and serial dates.

Limits are 16 MiB per file, 32 MiB unpacked, and 10,000 rows, 250,000 cells or 16 MiB of text per result. Paging streams worksheet rows and retains the selected page. It scans the whole worksheet to count rows and determine width. The shared string table is streamed into a text index. The 500,000-node limit still applies to workbook metadata and relationships.

Process steps that run: start, end, AND/OR/XOR gateways, timers, script task, user input task, subprocess, start process, receive and send message, send email, create group, set group attributes, add and remove group members, create user, deactivate user, change user type, create folder, move document, lock document, unlock document, delete document, delete folder, call integration, write and delete records, write to and delete from a data store, write to multiple data store entities, sync records, edit and delete groups, add and remove group administrators, complete task, cancel process, update constant, move and rename folder, export process report. Update constant takes an environment-specific Text, Integer or Boolean constant and, like the group and user steps, a model last saved by an administrator. Group and user steps need the process to be moved on by an administrator, and refuse to deactivate or change whoever runs them.

Reactivate user, Increment constant, Execute stored procedure and the two data store entity exports are also steps. No package with them was available, so Papillon stores them under the names of their functions and an imported one may need choosing again. Increment constant works on an environment-specific Integer constant and gives `OldValue` and `NewValue`.

**Start Process** returns ac!ProcessId and ac!ProcessInfo.pp.id. If the child finishes immediately and the runner can view its model, ac!ProcessInfo.pv holds the final variables. Otherwise pv is null. Use a synchronous subprocess to wait for a child. In `a!startProcess`, `onIncomplete` runs instead of `onSuccess` when `isSynchronous` is true and the process waits for something. Processes can start each other 50 deep and 5,000 at once; beyond that the step stops with an error.

**Write to Data Store Entity** prefers ValueToStore. An imported step can instead have one custom input. Empty batches and ambiguous custom inputs fail before writing. On success ac!StoredValues contains the saved rows and ac!ErrorOccurred is false.

**Send E-Mail** and a!sendEmail accept To, Cc and Bcc. Users and groups expand to addresses. Each address appears once, taking the first matching field in that order. Bcc stays out of the message headers. ReplyTo sets the reply address without adding recipients. Attachments takes one document or a list (16 MiB total). IsHTML defaults to true. Use BodyText with IsHTML false for plain text on a process step, or body in the expression.

**Lock Document** and **Unlock Document** use `internal2.lockdocument` and `internal2.unlockdocument`. Set Document to one file. Unlock before replacing, deleting, renaming or moving it, including through a package or folder. Package imports that leave the name and folder unchanged still succeed.

**Set Group Attributes** uses `internal2.setgroupattributes`. Set Group and supply an Attributes map. Values follow the same type checks as Workbench. These service identifiers and input names were tested with synthetic models only.

**Edit Document Properties** (`papillon.edit-document-properties`) takes Document and Name or Description. It follows Move Document ownership rules for uploads. It preserves the file extension, bytes and version. Read the description with `document(doc, "description")`. **Create Knowledge Center** (`papillon.create-knowledge-center`) takes Name and creates a top-level runtime folder. Pass ac!NewKnowledgeCenter to Create Folder as KnowledgeCenter. It uses ordinary runtime folder permissions.

**Generate Word document** (`papillon.generate-docx`) and **Generate PDF** (`papillon.generate-pdf`) create a new file. Set Name without the extension, optionally Folder, and save `ac!NewDocument` into a Document variable. The step reads the template with the running user's download rights. The output has the same access rules as an upload. Unfiled portal output stays with the originating visitor screen, including after a wait. A filed document stays in its folder after the screen expires. Generating a file, moving a document or creating a subfolder requires Editor access to a package destination. For runtime folders, the creator must be the person running the step or the process initiator, unless an administrator runs the step.

A related process may also generate or move a document into an existing runtime folder when the person who saved the running model version is still an active administrator. Check how the model chooses a case folder before saving it as an administrator. The runner still needs access to the template and permission to move the source upload. This exception does not cover package folders, creating subfolders or deleting files and folders.

- **Generate text document** (`papillon.generate-text`) does the same with a UTF-8 .txt or .html template and makes a file of the same kind. In HTML, values from Data are always shown as text, never as markup.
- Set Template to a Word .docx document without an opening password. Save old .doc files as .docx first. Put `{{customer}}` in a body paragraph (or use `###customer###`) and supply `a!map(customer: pv!name)` as Data. Word keeps the other parts and uses the first run's formatting for each replacement. Missing markers in Data stop the step. When `marking.text` is set, Word adds it above the template header and below the footer, including first and even pages across sections. Word fills markers in the body and standard headers and footers, including text boxes and their table cells. Each paragraph inside a text box is processed separately from the surrounding paragraph. Lists do not create additional rows. Use trusted templates, since embedded files and links are preserved.
- PDF prints the body text of a Word template, including text boxes after their surrounding paragraph, or a UTF-8 .txt template. Alternatively leave Template empty and set Interface to an expression such as `rule!APP_Receipt(order: pv!order)`. This prints titles, labels and values in text layouts, excluding hidden components and password fields. It omits graphics, grid rendering and layout styling. Text wraps at 84 characters and 50 lines per page. The font supports printable Latin-1, the euro sign and common typographic punctuation. Any other character stops the step and is named in the message; use a Word document for such text.

**Update user profile** (`papillon.update-user-profile`) accepts User, FirstName, LastName, Email, Department, Supervisor and Zone. Null, blank or omitted inputs keep their current values. **Change user group memberships** (`papillon.change-user-groups`) takes User and lists AddGroups and RemoveGroups. Only direct memberships change. A group on both lists or an invalid group stops the whole step. Both steps require an administrator to save and run the model. Process steps cannot edit, demote or deactivate an existing administrator or change their direct memberships. Change User Type can still promote a basic user. Keep the rules supplying that step’s inputs under administrator control. These four steps use Papillon IDs pending verification against an export.

**Remove group members** removes direct users or nested groups from one group. Members of a nested group stay in that group. An administrator can attach or detach a subgroup that includes administrators. This changes inherited access but leaves direct memberships and sign-in groups intact. Adding a subgroup requires an existing group that does not already contain the target. A step can remove a direct membership left by an absent account. Adding a user still requires an account. Membership rules still apply. Save `ac!Warning` for a message naming people retained by a rule, or `ac!StillMembers` for the User list. This includes rules on nested groups that remain attached. No matches give a null warning and an empty list. The process must be saved and run by an administrator. The step uses Papillon’s own ID `papillon.remove-group-members` and the `UsersAndGroups` and `Group` inputs seen in Add Members to Group exports. We have no export of the removal step to check its Appian ID or input names.

### Imported forms and processes

**Slow connections.** Ctrl+K opens the object search immediately. You can type while the objects load or close the dialog and start again. The Design Library uses the current search text when its list arrives.

**Design mode.** Editing a property keeps comments around its value. Moving or deleting a component in a list leaves comments between components in place. Comments inside a deleted component go with it. The Chromium check compares the complete expression after undo and save, including calls with named and positional rule inputs. It also compares the saved process model after moving a step and undoing the move.

**Large editors.** When a record type has more than 50 list columns or more than 50 fields eligible for field security, the corresponding table offers a filter and shows 50 rows at a time. Moving a column changes its position in the full list, including across page boundaries. A field security change updates just that field. In a site, editing the display name keeps the preview navigation in place. Moving a page within a group reuses the existing page cards. The limit of ten entries per group still applies when saving.

**Record pages and grids.** An unavailable record opened inside a site keeps the site menu and a link back to the page. Grid refresh stays with the search field on narrow screens. When you enter a database table name in New Record Type, the form previews changes to lowercase and underscores before saving. Existing tables chosen from the list keep their exact names.

**Steps so far.** Monitor > View Details and the admin process page show the initiator or a model or system administrator each step’s times, elapsed time, runner, errors, round and multiple copies. Task completion uses the submitter. Reassignments and returns use retained audit entries. Open durations are as of viewing. Times include waits. Step batches are saved with each advance. Removing a process immediately hides its steps and queues their deletion in the same transaction. Failed archival keeps the steps visible. Older servers keep writing the same recent log (up to 500 entries). Open it for earlier steps with no detailed history. Archived summaries still use that log.

**Background cleanup.** Engines commit at most 1,000 step batches, expired sessions, screens, saved screen replies, bulk answers or old login entries per deletion batch. Each bulk key expires together with all its answers. Busy screens and unfinished backlogs can wait for another pass. If audit retention is enabled, each pass removes at most 20,000 entries from the verified prefix, stopping before the first recent entry.

**Process variables.** Both viewers show the saved values and the running model’s types. Names come from the current directory, readable documents and visible record titles. An unavailable name or a reference beyond the first 200 distinct lookups falls back to its identifier or stored fields. Date and time values use the reader’s zone. Dates alone keep their calendar day. Expand lists longer than five items or choose Show raw JSON. Encrypted text stays masked in both views.

**Pause and resume.** In Monitor or on a process page, system administrators and administrators of all affected models can pause a process and its synchronous subprocesses. Independent processes continue. Resume the parent first. A child paused separately stays paused. Open tasks remain visible and editable. Submit, assignment changes, quick tasks, repairs, retry and upgrade must wait. Cancelling still works. The engine keeps the original deadlines, queued messages and child results. Due work becomes eligible on resume. Failed steps still require a separate retry. The audit records the selected process and how many processes were affected.

The job metrics count overdue jobs on manually paused processes as waiting. Failed jobs still count as failed. Health and the late-job count use the same one-minute grace period. During upgrade PostgreSQL builds indexes for the queue, task list, quick tasks and process details concurrently.

On PostgreSQL, Monitor and Admin process list queries have a 1.6 second limit or the operator’s shorter statement timeout. A timeout asks for a narrower search and returns no partial list.

**Monitor bulk actions.** Under Process Activity, filter by status and search by process name, ID, model or initiator. Process names are searchable only by people who can open them. Select individual rows across pages or all matches up to 1,000. When there are more, narrow the filter or select the first 1,000 shown. Changing the filter clears the selection. Confirmation applies to the selected IDs. Each process has its own transaction, permission check and result. Cancel, pause and resume require administration of the affected models. Retry failed steps requires a system administrator. The results distinguish a refused retry from a step that ran and failed again.

Monitor keeps a request key for each unacknowledged Apply on the open page. Reapplying the same selection and action there after a lost reply returns each committed result and continues unfinished work. A new confirmation after a successful reply or a page reload starts a new request. The API accepts an optional key of 1–64 bytes per user. Reusing it with a different application, action or ordered list of IDs returns 409. Results are retained for one day. Unkeyed calls remain independent.

During a rolling upgrade, finish upgrading running nodes before pausing. An older node cannot join while a process is paused. The process API keeps the existing status (`paused` means a step failed) and reports a manual pause separately as `held`.

Papillon has been checked with a third-party package on an isolated PostgreSQL server. All 82 objects opened in Workbench. Sending an empty change through its save API and exporting preserved all 87 files outside the package metadata byte for byte. A normal Save is disabled on a clean editor. This check says nothing about an editor rebuilding a model after a real change or about another system accepting the result.

**Shared tables.** Some exports use different spellings for a record table and a custom data type without a JPA table annotation. When removing underscores from the type name gives a record table with the same columns, the type uses that table (see [Assumptions](#assumptions)). When the columns differ, Papillon keeps two tables and warns on import. If they should share rows, check the keys and column types, then set a mapping in the import customization file before deploying to an empty database.

```properties
datatype.{urn:example:inventory}Stock_Item.TABLE=stockitem
```

This Papillon extension adds an explicit table annotation to the schema. The namespace and type name identify the type. The setting is remembered for this environment, so later imports without the file keep it. A different mapping in the package cannot be overridden. Use lower-case ASCII letters, digits or underscores, up to 63 characters. The annotated schema travels on export. On an existing installation reconcile data separately before changing a mapping. An import never copies rows between the tables. The spelling match is a heuristic. We could not establish a universal default naming rule.

**Constants.** User or Group values retain the individual [runtime types](https://docs.appian.com/suite/help/26.6/fnc_informational_runtimetypeof.html) of users and groups. For customization use `user:alex` or `group:group-uuid`, comma-separated for lists. The nested XML discriminators 4 and 5 are inferred from package conventions. Group references were observed in a real constant. Users and mixed lists were tested with synthetic fixtures. Reimport the original package to refresh previously misread constants that still have identical XML.

**Constants and customization files on import.** A constant marked environment specific, or once set by a customization file here, keeps the value it has here when a later package brings another one. Name it in the customization file to change it. A line that names something the package doesn't contain is reported in the log and changes nothing. A line with a value of the wrong kind stops the import.

**Expressions and forms.** Papillon makes the following compatibility choices where exact behavior is uncertain.

- A stored interface reference can supply a removed named input. Papillon skips that argument without evaluating it. Check the caller if a filter or refresh appears ineffective. The unchanged Workbench preview follows the stored call. New calls by name still report unknown inputs.

**Upgrades and concurrent edits.** These are Papillon assumptions. The [upgrade check](OPERATIONS.md#check-for-rows-left-behind) detects populated old tables when an implicit data store mapping follows a matching record table without underscores. Explicit table mappings take precedence. It cannot establish that the two tables belong to the same application. Resolve differences before permitting writes.

In a multiline expression editor, Tab indents. Press Escape then Tab to move to the next control without closing a dialog. If suggestions or Find are open, dismiss them first. Press Escape twice in the editor to close the dialog. Workbench restores keyboard focus after closing node settings and when switching plan tabs.

Workbench compares stale saves with the version each designer opened. Independent edits can merge. Changing record field or row permissions requires a fresh version, and a change to either blocks older saves. A conflict returns HTTP 409 and adds no version. Restoring an earlier version is itself a new save.

A record action form whose inputs include a copy of the record (its key and at least one more value) remembers the visible stored fields. A form given only the key, such as one adding a comment, isn't checked. A validating submit locks the row and rejects stale edits before running saves, including a process start inside the button. Reopen the form to edit the new version. Calculated fields and related rows are excluded. This check does not cover arbitrary page saves, rule-backed rows, nonvalidating buttons or changes after an asynchronous handoff. The browser ignores repeated submit clicks while one is queued. Independent forms can still create duplicates. Use a unique business key when needed. Session expiry closes dialogs and requires signing in again. Unsent edits can be lost. Check whether the first request committed before repeating it.

**Remote failures.** With automatic conversion enabled, Papillon expects JSON when the response's content type is JSON, including a +json subtype. A malformed success body then fails conversion. An empty body, or text under another content type, is passed on as text. The response limit is 20 MiB. Valid JSON can still lack required fields. Validate the application's response contract explicitly.

A [Call Integration](https://docs.appian.com/suite/help/26.6/Call_Integration_Smart_Service.html) step doesn't pause when the integration fails. The process carries on with the Success and Error outputs, so check them in the model. Papillon also writes a warning in the process history. A process can finish with the local row saved and nothing sent. A timeout can occur after the other service committed, so use an idempotency key where supported.

**Older embedded values.** Before upgrading a database below schema 6, [run `papillon check-embedded`](OPERATIONS.md#preview-schema-6). Old data store display strings did not escape comma-space between fields or semicolon-space between list items. Even a successful conversion can split text that contained either separator.

**Large lists.** On the server, each `a!queryEntity` result must fit within `query.max-kb` (default 1,024 KiB). This includes a single page, an aggregation or all matching rows or groups from startIndex with batchSize -1. An oversized result fails without returning a partial page. The browser sample has no such setting. Positive batches and database record queries retain the 10,000 limit. Use explicit paging or database aggregation for larger sets. An entity query with fetchTotalCount false returns -1 for the count. For a link field with more than 200 visible links, the browser offers local search and pages of 100. The screen still evaluates and transfers the full list. The filter applies only to those links and resets on redraw.

**lookup, percentile and friends.** `lookup` returns -1 (or its third argument) for a missing value and a list of positions for a list. `percentile` and `quartile` interpolate linearly between sorted values, counting the lowest as 0 and the highest as 1, and skip nulls. `urldecode` turns `+` into a space and leaves malformed `%` sequences as written. `updatecdt` sets each field its map names, item by item when given lists of equal length. `cleanwithtrim` removes control characters and extra spaces.

**Design Guidance.** Performance warnings show the object and line of a repeated query or call to a querying rule. Checks include grid values and row background colors in saved interfaces, reports and record lists. These are static checks. They can flag a conditional branch that rarely runs and miss dynamically selected rules.

**Expression limits.** To keep one expression from stopping a server, a text value can be at most 10,000,000 bytes, an expression can nest at most 1,000 levels of operators and brackets, rules can call each other 400 levels deep, and a list, map, data type value or partly applied function can nest 100 levels deep (a data type value counts twice, so stored values can always be read back). A RECORD_ACTION refresh variable reruns only after a record action opened from that screen completes. Each limit raises an error naming it.

**Mail and integrations.** The [deprecated function](https://docs.appian.com/suite/help/24.4/Appian_Functions.html) `getProcessModelEmail(pm!id)` uses the [model UUID address convention](https://docs.appian.com/suite/help/25.1/Email_on_Appian_Cloud.html) with the domain from `smtp.from`. This local choice does not create a mailbox. Configure inbound routing separately. Outgoing messages use the approved SMTP sender. UTF-8 text and HTML body documents support [template keys](https://docs.appian.com/suite/help/26.3/Configuring_Delimiters_for_Document_Generation_Smart_Services.html) such as `###owner###` supplied by `ae-key-owner`. Papillon escapes HTML substitutions, performs one pass and stops on missing keys. Review fixed addresses and links inside template files separately from constants. For an API key use a header and provide the secret locally. Query-string keys are refused. Requests carrying an API key do not follow redirects. Call Integration exposes Success, Result, Error and ConnectedSystem. A model can end normally after an HTTP failure. Check its failure branch before relying on the local confirmation.

**Robots.** Papillon does not execute robotic processes. In Plug-ins, map the reported step ID to a process model that finishes synchronously. Match its result variable names and types to the step outputs. Test both a failed result and a successful result with real downstream inputs. A stand-in can satisfy the step while a later expression still needs an absent rule. Import checks also inspect process input and output expressions, custom process variable types in the `urn:com:appian:types:` namespace family, start and task forms and direct outbound integration references. A warning can refer to an original dependency bypassed by a substitute.


## Entity exports and task actions

In a save, `a!exportProcessReportToExcel` and `a!exportProcessReportToCsv` take named inputs `report`, `documentName` and `saveInFolder`. Optional `filters` apply to report columns. Use one kind of `context` per export (process IDs, process models, groups or users). My Tasks always uses your assignments. Visible columns follow report order and include headers unless `includeHeader` is false. The export observes report access, candidate and export limits and returns `fv!newDocument`. Only new files with default layout and delimiter are supported.

Use `a!writeToMultipleDataStoreEntities(valuesToStore: ...)` with a list of `a!entityData(entity, data)` from one data store. A failure rolls back all writes. Read the saved pairs from `fv!storedValues`.

In a save, use `a!exportDataStoreEntityToExcel` or `a!exportDataStoreEntityToCsv` with named inputs `entity`, `documentName` (without extension) and `saveInFolder`. Optional inputs are `filters`, either `selection` or `aggregation` from an entity query, and `includeHeader` (default true). The caller needs access to the data store and permission to add documents to the folder. Hidden fields and row restrictions from record types sharing the table apply. The query size limit, export row and file limits, spreadsheet escaping and Excel marking apply. Each call creates a file and passes `fv!newDocument` to `onSuccess`. For Excel, pass a readable `template` document to put the export in a new copy of a workbook. Optional `sheetNumber`, `startRow` and `startColumn` count from zero and default to zero. Existing formulas take precedence over incoming cells. Header and data rows keep the destination cell styles. See the Excel Tools limits above. Updating documents in place and alternate delimiters are unsupported.

`a!acceptTask(taskId: ...)` and `a!reassignTask(taskId: ..., assignee: ...)` use the task page's permissions, including the step's choice of who can get the task from its owner. Appian also lets process managers reassign past that choice. Papillon doesn't. Supply one active user or username. Both support onSuccess and onError. Monitor can retry failed steps, and Repair can resume a selected rule or error step. Neither pauses or resumes a whole process.

## Nested entity queries

In `a!queryEntity`, group or aggregate a scalar field such as `garage.site.city` or `garage.site.bays`. Use distinct aliases when two paths end with the same field name. Group by fields from one list at a time. COUNT, DISTINCT_COUNT, SUM, AVG, MIN and MAX can measure that list or an independent list.

For example, group by `stops.city` and sum `nums`. A row with stops East, East, West and numbers 2, 2, 5 adds 9 to East and 9 to West. A count of `stops.city` in the same query gives East 2 and West 1. Empty grouping lists go in the null group. An empty measured list adds zero to counts and no values to other measures.

Paths that share a list must use the same list level. For example, grouping by `stops.city` and summing `stops.codes` is refused when each stop has its own list of codes.

When a filter crosses a list, `<>` and `not in` require that no child match. Use `is null` to find parents with no non-null child value, including missing or empty lists. A positive filter matches once per parent, even if several children qualify.

## Stored procedures

Publish a PostgreSQL routine in `appdata` and list its lowercase name in `custom.properties` on every node. Restart the nodes. Both settings default to empty. Use comma-separated names. Restrict the lists to routines suitable for all designers and callers of their screens. They use the Papillon database account and bypass record rules. Review permissions, side effects and any SQL inside each routine.

```properties
procedures.query=lookup_customer
procedures.save=change_address
```

Use the literal routine name in a direct call, and supply each named input exactly once. Input names ignore case and bind in catalog order. Invalid values give an error naming the parameter. Errors inside the routine leave the SQLSTATE in server.log and give the caller a generic error. The data source is `jdbc/Papillon` (alias `appdata`). Query calls take stable or immutable functions only. PostgreSQL doesn't enforce that a stable function only reads: one can call a volatile function that writes, and it runs as Papillon's database account, outside record security. Allow only routines you have reviewed, and review them again when a database script changes them, because query calls run whenever a screen is shown, including on public portals. Expect a map with `success`, `results` and `parameters`, or `success: false` and `error`. For an ordinary function, `results` contains one list of up to 10,000 rows and 8 MiB of encoded row data. Exceeding either limit fails the call. On nodes exposing routines the native pool resets session state before the next checkout, including after errors. A routine can still affect later statements within the same transaction.

```text
a!executeStoredProcedureForQuery(
  dataSource: "jdbc/Papillon", procedureName: "lookup_customer",
  inputs: a!storedProcedureInput(name: "customer_id", value: ri!id)
)
```

Inside saveInto, use `a!executeStoredProcedureOnSave` with the same arguments for a function or procedure. Read function rows from `fv!resultSets` or procedure outputs from `fv!parameters` in onSuccess. An error rolls back the call before onError runs with `fv!errorMessage`. The surrounding transaction controls commit. Leave autoCommit false and use timeout values of 1 to 30 seconds.

The allowlist enables every overload of a name. Papillon matches the full set of input names, then prefers matching value types (bigint, double precision and text for ordinary numbers and strings). Ties fail. Null supplies no type preference. Empty lists and lists of nulls cannot distinguish array element types. Avoid variadic routines.

Inputs, procedure OUT and INOUT parameters, function results and cursor columns support these PostgreSQL types and their arrays.

- Integer and floating-point types, numeric, boolean, text and varchar. Numeric becomes a double-precision Decimal.
- UUID as text.
- Date, time and timestamp. For time and timestamp with time zone, Papillon sends typed values in UTC and converts results to UTC. Include an offset when passing text to these types.
- JSON and JSONB. Pass a map, list, number, boolean or already encoded JSON text. Objects and arrays come back as maps and lists.
- For an array, pass a list such as `a!storedProcedureInput("ids", {7, null, 9})`. An empty list gives an empty array. A null input gives SQL NULL. Null elements keep their positions.
- For rectangular arrays up to six dimensions use nested lists, for example `a!storedProcedureInput("matrix", a!fromJson("[[1,null],[3,4]]"))`. Nested brace literals flatten. PostgreSQL lower bounds are discarded. For JSON and JSONB arrays each outer item is one document, including a nested list.
- On the native server a named composite in `appdata` becomes a map and an array of composites becomes a list of maps. Match field names without regard to ASCII case. Omitted fields become null and extra names fail. The fields can themselves be supported arrays or composites, up to 12 levels deep.

A function can return a refcursor or a set of refcursors. A procedure can return OUT and INOUT refcursors alongside ordinary outputs. For an INOUT cursor on a procedure or function, pass `a!storedProcedureInput("entries", null)` to let PostgreSQL choose a name when the routine opens it, or supply a fresh name as text. A function can also return ordinary columns alongside cursors. In that case the first result set holds all the ordinary rows, even when empty. The cursor sets follow in row order and then column order. For example, two rows with one cursor each produce three sets. A function returning only cursors has no leading row set. Each cursor gives one list of rows in `results` on query or `fv!resultSets` on save, in return order. A null cursor gives an empty list. Ordinary procedure outputs stay in `fv!parameters`.

Open new cursors with distinct names of 1 to 63 bytes and use distinct column names. Papillon closes extra cursors opened by the procedure or cursor function before fetching rows, then closes each returned cursor after reading it. Ordinary function rows and all cursors from a call share a limit of 10,000 rows and 8 MiB of JSON row data. Oversized results roll back the call. Independent commits are unsupported.

## Expression helpers

- `a!startsWith`, `a!endsWith` and `a!isInText` compare case-sensitive text. `leftb`, `midb`, `rightb` and `replaceb` accept bare or `a!` names. Positions start at byte one. Only UTF-8 is supported. Reads omit partial characters and replacements must line up with character boundaries.
- `a!swissFranc` formats amounts with optional apostrophes and CHF prefix. `urlwithparameters` encodes each name and value, preserving the path, query and fragment. Pass an empty list of values to leave every value blank.
- `torecord` reads simple XML elements into a custom data type supplied as a type reference or typed value. Use matching field names and repeat elements for lists. Supports text, numbers, booleans, dates, times and timestamps. No nested objects, attributes, schema validation or namespace checks.
- `userday`, `usermonth`, `useryear`, `userweekday`, `userweeknum`, `userdayofyear`, `useredate` and `usereomonth` first convert timestamps to the user's zone. Dates keep their day. Week starts run from 1 (Sunday) to 7 (Saturday). These functions, `userdaysinmonth` and `userisleapyear` use the Gregorian calendar. `isInDaylightSavingTime` checks the instant in a named zone or the user's zone. A date alone means local midnight. `userlocale` defaults to the current account and uses en_US for a blank preference.
- Saved and read-time calculations support `a!customFieldSum`, `a!customFieldSubtract`, `a!customFieldMultiply`, `a!customFieldDivide`, `a!customFieldConcat`, `a!customFieldDateDiff`, `a!customFieldDefaultValue`, `a!customFieldMatch`, `a!customFieldCondition` and `a!customFieldLogicalExpression`. Use direct references on the same record type or values from `rv!record`. Related rows are attached later. Arithmetic uses ordinary Papillon numbers and returns null for null inputs or division by zero. Date differences count whole elapsed units. Use named match branches and repeat `default` for successive fallbacks.
- `a!userRecordFilterList()` returns one Status filter for a Boolean `active` field. It defaults to Active and also offers Inactive.
- `a!latestHealthCheck()` runs Papillon’s live Admin console health check for system administrators. It returns startDateTime, runStatus and the report as structured data. Papillon keeps no scheduled Health Check files, so zip is null.
- `a!doesUserHaveAccess` checks that the current user can read all requested record fields. Row restrictions still apply when querying. `a!groupsByType` takes a group type UUID and returns a data subset ordered by name then ID. Sort by groupName, description or id. The default batch is 1,000 and the maximum is 10,000.
- `numprocessesforprocessmodelforstatus`, `numtasksforprocessmodelforstatus`, `numontimetasksforprocessmodel`, `numoverduetasksforprocessmodel` and `averagetaskcompletiontimeforprocessmodel` take a model UUID. Only system and model administrators can read totals. Optional subprocess traversal stops at models the caller cannot administer. Archived instances are excluded. Failed processes are paused, so problem and paused select the same processes. Tasks without deadlines count as on time. Completion time averages elapsed days since task creation through completion or now, excluding cancelled tasks.
- `numontimeprocessesforprocessmodel` and `numoverdueprocessesforprocessmodel` compare completion or now with the deadline in the instance’s saved model version. Fixed relative minutes, hours and days and literal dates or timestamps work. Missing, disabled and expression-based deadlines are skipped. Cancelled processes are excluded.
- `averagetasklagtimeforprocessmodel` and `averagetaskworktimeforprocessmodel` use the first retained `a!acceptTask` audit event for each accepted or completed task. Lag runs from creation to acceptance, work from acceptance to completion or now, in days. No observations returns null. The task page does not record this event. Earlier tasks and tasks with no recorded acceptance are omitted. The same model administrator and subprocess checks apply.
- `a!isBetween(value, upperLimit, lowerLimit)` excludes both endpoints. Use numbers, dates or date-times.
- `a!addDateTime` and `a!subtractDateTime` take startDateTime, years, months, days, hours, minutes and seconds in that order or by name. Month changes clamp to the last valid day. `userTimezone()` returns the current user's zone ID.
- `a!entityDataIdentifiers(entity, identifiers)` supplies one or more keys to `a!deleteFromDataStoreEntities(dataToDelete: ...)`. Existing entity/data pairs still work.
- `a!isPhoneNumber` and `a!formatPhoneNumber` recognise ten digits with US or CA in countryCode, or a +1 prefix. Area and exchange must start with 2–9. Spaces, parentheses, dots and hyphens are ignored. No area-code lookup, distinction between +1 regions, extensions or other calling codes. Formatting defaults to E164 and supports NATIONAL, INTERNATIONAL and RFC3966. Unrecognised numbers pass through unchanged.

Since 2026-12-22 these follow Appian's published descriptions, which changes some answers:

- `todate`, `todatetime`, `totime`, `tointeger`, `toboolean` and `len` accept several values or lists, and `find`, `search`, `date`, `time`, `ceiling`, `floor` and the date arithmetic functions work through lists.
- `length` counts only values that aren't null. `append` and `insert` keep the list's type, so a value that doesn't fit becomes null. `insert` accepts several positions.
- `and` and `or` ignore nulls inside lists. `text` drops extra decimals instead of rounding them. Use `fixed` or `round` first when you need rounding.
- `a!round`, `a!roundup` and `a!rounddown` use two decimal places when none are given, and `a!round` rounds halves to the nearest even digit.
- `soundex`, `frequency`, `insertkey`, `extractanswers` and `topaginginfo` were missing before.

Not the same as Appian's documentation yet: a boolean joined to text reads Yes or No, `isnull` of an empty list is true, and an interval prints as `0 02:04:05`.

Subtracting times or date-times produces a signed day-to-second interval with millisecond precision. Time differences used to return milliseconds. Plain date subtraction stays an integer count of days for saved expressions. Add or subtract intervals from date-times and times, or compare them with day counts. `todecimal` gives fractional days and `tointeger` truncates intervals toward zero. JSON clients receive days.

Use `intervalds(hours, minutes, seconds)` or `tointervalds("-1 02:03:04.125")`. The day and fraction are optional. Numeric input means days. The default text uses that same form. `text(value, "d HH:mm:ss")` also works for whole days. Hours wrap at 24. Component functions such as `hour` keep the sign.

- For an assignment picker, `a!groupMembers(group: ri!team, pagingInfo: a!pagingInfo(1, 25))` returns a subset with `data` and `totalCount`. Omit paging for the full list. By default users sort by username before groups sorted by ID. Pass one or more `a!sortInfo` values in pagingInfo to sort before paging. `username` sorts users by login with groups tied after them in ascending order. `name` compares first and last name together with group names, ignoring case. `type` sorts GROUP before USER ascending. Ties use the default order.
- `displayvalue({2,3,1}, {1,2}, {"Open","Closed"}, "Deleted")` returns Closed, Deleted, Open in selection order. A scalar key gives a scalar answer.

- `a!jsonPath(value, expression)` returns JSON text. A single child keeps JSON quoting, while a wildcard or filter produces an array. Supports RFC 9535 paths through serde_json_path, with a 1 MiB input limit, 512-byte path limit and restrictions on recursive scans, unions and nesting.
- [`toxml(value, format, name, namespace)`](https://docs.appian.com/suite/help/26.10/fnc_scripting_toxml.html) writes compact XML, or indents it when format is true. A top-level list produces one element per entry. Wrap the result if you need a single document. The default name and namespace come from the package XML Schema types for primitives, the qualified name for CDTs, or the Appian system type for dictionaries, PagingInfo, SortInfo and DataSubset. Other values fall back to `value` without a namespace. Set namespace to empty text to omit it. Papillon’s `a!toXml` keeps its single `value` root by default. Both use field names, `item` for nested list entries, ISO dates and empty elements for null. They escape text and namespaces, reject invalid unprefixed names and XML characters, and limit the entire result to 10,000,000 bytes. They omit schema and per-field type annotations.
- `xpathdocument(docId, expression, prefix)` uses the download permission check and PostgreSQL XPath 1.0 on uploaded UTF-8 XML up to 16 MiB. Returns the XPath string value. `xpathsnippet` returns a text list from inline XML. No URL fetching. The prefix for a default namespace is `ns` unless specified. DTDs are refused.
- `a!isPageWidth` uses the browser viewport at screen open, then follows the screen container as it resizes. Outside a screen it returns false. `a!isNativeMobile()` is false in Papillon’s web client.
- `gcd`, `lcm`, `factdouble`, `sqrtpi`, `multinomial`, `isnegativeinfinity` and `ispositiveinfinity` support numeric expressions. GCD, LCM and multinomial return integers. Fractional inputs to multinomial and factdouble truncate toward zero after checking for negative numbers. `a!distanceBetween` estimates metres on a sphere of radius 6,371 km.
- `a!userRecordIdentifier` returns active User identifiers keyed by username. Pass the returned recordType and identifier to `a!queryRecordByIdentifier` or `a!urlForRecord`. The built-in summary exposes username, firstName and lastName. Use `a!userRecordLink(label: "Owner", user: ri!owner)` in a signed-in screen. `supervisor` reads the assigned manager. `a!documentFolderForRecordType` gives a virtual folder for a readable type with a Document field. Moving an upload there requires Editor access and ordinary upload ownership checks.
- `a!recordFilterChoices` and `a!httpFormPart` construct named values. The [multipart Body expression](OPERATIONS.md#oauth-2-and-multipart-integrations) accepts one part or a list.

## Encrypted Text

On a native server, choose **Encrypted Text** for an interface input, process variable or task input. Keep the type through every mapping, including the task's Save into variable. Use a password control for entry and display.

```
a!encryptedTextField(label: "Access code", value: ri!code, saveInto: ri!code)
```

The control seals input before running its saves, including saves into an untyped local variable. A declared `EncryptedText` variable also seals text assigned to it. Empty input clears the value. Compare two values on the server with `pv!code = ac!confirmation`. Equality and inequality are case-sensitive and accept ordinary text on either side. The evaluator allows 20 decryptions for comparisons per evaluation context. Comparing two encrypted operands uses two. Loops, list comparisons and nested rules share that budget. The next decryption raises an error. The server uses a constant-time comparison for equal-length byte strings. Length can still be inferred. A fresh evaluation gets a new budget, so restrict access to comparison rules and limit repeated attempts. Ordering, searching and grouping encrypted values are unsupported. `text()`, ordinary fields, the variables inspector, Monitor, exports and writes to Text record columns get `********`. A record cannot round-trip the secret.

Runtime state in PostgreSQL uses AES-256-GCM with a key derived from `secret.key`. The Base64 payload contains version byte 1, a random 96-bit nonce, ciphertext and the authentication tag. Unversioned development ciphertext is unsupported. The additional authenticated data (AAD) is constant. A database writer can copy a valid ciphertext between rows using the same key without breaking authentication. Keep the same key on every node and back it up separately. A damaged value or a different key prevents decryption. The browser-only sample cannot keep a server key and refuses encrypted entry.

- Only an interactive encrypted field receives the clear value, after normal screen or task access checks. System administrators and every member of a group assigned an open shared task can open the form and see the value in their browser, even on a read-only field. Accepting the task later cannot recall values already delivered. Use HTTPS, restrict task assignment and trust the people who design the forms and comparison rules. A public portal is public.
- Only runtime values are protected. Keep real secrets out of design expressions, saved test cases, URLs and package XML. The model editor and package import reject nonempty Encrypted Text defaults and literal task inputs. Use synthetic data in tests.
- Before reopening an upgraded installation, [migrate older values and follow the key rotation procedure](OPERATIONS.md#encrypted-text-maintenance). Historical design revisions, untyped copies and backups need separate review. Papillon cannot exchange encrypted values with Appian. Connected system credentials retain their existing encryption format.

## Interface media and actions

In Workbench, build a form with **Builders → From a record type**. You can add **Number cards** and **Title with a button** from **Patterns** in succession. Both are part of the saved expression.

When a page request loses its connection or receives a server error, **Try again** reopens the current page. A failed upload asks you to select the file again. If a screen button loses its answer, pressing it again retries the pending event with its original key. This protection covers screen events only. Selecting a file again starts a new upload.

For signed-in uploads, the files in one request and their pending descriptions commit together. The upload limit applies to their combined size. If the connection breaks after commit, the browser cannot tell whether the upload finished. Check before sending it again.

If all database connections are busy, wait and retry. A timed-out or cancelled query can be retried. If PostgreSQL runs out of disk space, an administrator needs to free space first. The native server logs each of these causes and oversized requests at most once per minute per node. The supplied systemd service restarts a failed node. With standalone `papillon start`, start it again after an abrupt stop. PostgreSQL rolls back open transactions when the connection closes.

Dates accept left, centre and right alignment. Date and time inputs use browser controls. [Time display](https://docs.appian.com/suite/help/26.12/Time_Component.html) shows the localised clock time. A time alone keeps its wall-clock value. A datetime uses the session time zone.

Progress bars accept THIN and THICK. Gauges support alignment, size, tooltips and icon colours. [Milestones](https://docs.appian.com/suite/help/26.12/Milestone_Component.html) can run vertically or horizontally with line, dot or chevron markers and per-step links. Tags support size, alignment, links, borders, tooltips and icons at either end. Stamps include EXTRA_TINY and tooltips.

Use [image field](https://docs.appian.com/suite/help/26.12/Image_Component.html) `isThumbnail: true` for an expandable gallery. Papillon also accepts `isGallery`. Size GALLERY lays out square tiles. User images show initials on the supplied background colour. Linked images keep their own links. Video fields and billboards accept `a!webVideo` with a direct HTTPS source or a YouTube or Vimeo URL.

Editable text and paragraph fields show a live count with `showCharacterCount: true` and `characterLimit`, using the browser’s UTF-16 length. Buttons with `loadingIndicator: true` show progress and disable repeat clicks while their event is pending.

Buttons and submit links with a `validationGroup` check only matching fields. Group names ignore surrounding spaces and ASCII case. Submitting without a group checks ungrouped fields. On a non-submit button, supplying a group or setting `validate: true` requests validation. Explicit `validate: false` skips validation, including on a grouped Cancel button. In Workbench, choose Behavior on the input and button to give them the same group.

Submit links support saves and validation groups. On signed-in screens a [process link](https://docs.appian.com/suite/help/26.12/Start_Process_Link_Component.html) opens a start form in a dialog. The server reads parameters from the evaluated link. A supplied `bannerMessage` appears on successful submission after any chained forms. Closing the dialog early skips the banner.

[Record actions](https://docs.appian.com/suite/help/26.12/Record_Action_Component.html) use the action's title and icon. Menus, sidebars, primary toolbars and calls to action use Papillon styling. `openActionsIn` works as on a grid. The server checks visibility on load even for menus, then resolves the action and record again on opening. Deferred security checks are unsupported.

### Monitor archive

Archived Processes searches visible summaries by process name, model name or exact ID. The monitor API accepts `archiveSearch` and a zero-based `archivePage`, and returns `archiveMore` to indicate another page. Add `archiveOnly=true` to omit unrelated metrics. Live process activity retains its own limit.

### Saved rule tests

Papillon stores saved cases by rule or decision UUID in `META-INF/papillon-tests.json` outside object XML. This is Papillon metadata. Import into Appian has not been verified. Exports include every saved case of the exported rules and decisions, so keep passwords and personal data out of test inputs. A package without cases leaves earlier imported cases in place. Compare reports a rule as changed only when import would replace its imported cases. See [pipeline tests](OPERATIONS.md#run-test-cases-in-a-pipeline) for local edit and empty suite behavior.

### Event history lists

Enable **Record Events** on a record type. In an interface, add **Event history list** from Display and supply the record type and identifier. For example, on a request view use

```text
a!eventHistoryList(
  label: "Request history",
  recordType: 'recordType!EQ Request',
  identifier: rv!identifier
)
```

By default the list starts with the latest 100 events, including custom labels and changes to fields mapped by this type. Choose **Load more events** for older entries. An inaccessible or missing record, or disabled tracking, gives an empty list. Portal service accounts receive an empty list. Papillon supports operations, actors and pagingInfo on this component. For example, use `operations: "Updated", actors: loggedInUser(), pagingInfo: a!pagingInfo(1, 10)` for the current user’s ten latest updates. A batch size of `-1` requests all remaining events, up to 100 at a time. Papillon also accepts `a!eventHistoryListField` and `recordIdentifier`.

[Event history](https://docs.appian.com/suite/help/26.12/Event_History_List_Component.html) accepts `pageSize` from 1 to 100. An explicit style defaults to 10 rows. Tracked changes honour `pagingInfo` first. The limit is 50 pages. PREVIEW_LIST shows up to `previewListPageSize` entries from the loaded page, with a dialog for the rest. FULL_LIST and TIMELINE page inline. The list supports an empty message, timestamp format, initials with a colour scheme and collapsible change details. IMAGE falls back to initials. Each render reads fresh events and `refreshInterval` also refreshes an idle screen. Per-variable refresh policies, interactive event filters and top-level comment composition are unsupported.

### Event records from imported applications

An [event data source](https://docs.appian.com/suite/help/24.4/Appian_Functions.html) in `a!eventHistoryListField` contributes to one timeline across the first 20 sources. **Load more events** reads the next batch across sources, newest first. The record query applies the caller's permissions and filters. A timestamp, user and comment can point to fields. The event type name can use `fv!data` and related fields. Search and reverse order apply to the rows loaded. Anonymous portals omit history. For a comment mapped to a record field, **Reply** adds one level of discussion. Set `allowUsersToReply: false` to show existing replies without accepting new ones. The same event record, field and comment text share up to 100 replies of 2,000 characters each across lists. Replacing the comment starts a different discussion. The event’s user and earlier respondents, except the sender, get one dismissible Home alert per discussion. Papillon checks access to the event row and comment when posting and again when showing alerts. Replies stay in Papillon and leave the source record unchanged.

For a Write Records node with event capture enabled, Papillon follows the configured relationship from the saved primary key to the event table. It inserts the supplied event type, user, timestamp, automation identifier and comment in the same node transaction. [Automation identifiers](https://docs.appian.com/suite/help/24.4/fnc_informational_a_automationid.html) are lists of integers. The writer pairs list entries by position and applies the whole sequence to each saved record. For example, two event types and two comments with one user give two events per record, both by that user. A scalar or one-item list repeats, an empty input supplies null and a null inside a list keeps its place. With no multi-item inputs the writer creates one event per record. Multi-item lists must have equal lengths, up to 1,000 events per record. A mismatch or a failed event insert rolls back the entire node. The mapping from generated input names to field UUIDs is inferred from export structure. List behavior and older node formats still need comparison with a live system.

A record view that passes a related record to a nested interface can load fields one more relationship away. Papillon infers that path only for two to-one relationships and a single unambiguous parent reference. This is an inference from the expressions. It does not change explicit query projections.

### Images in integer record fields

When a typed image upload is written to a non-key integer field on a record with an integer key, Papillon stores a local number. Only an upload owned by the writer can create this link. It must be a PNG, JPEG, GIF or WebP outside a portal. The image request checks the current record type, row, field and saved number. A bare integer cannot grant access. These numbers are local to the database. Existing Appian document numbers are not translated. The local link is a Papillon convention and does not implement Appian folder inheritance.

### Older record filters

In a record type’s user filter definition, `rf!cost` identifies the current type’s cost field for `a!queryFilter`. When evaluating a record, it reads the current row’s cost. Nested rules inherit this read-only field context. Names ignore case. Unknown fields are errors.

## Record headers and generated objects

When extending an application, the Artificer can link new records to a visible record in that application by its single key, whatever the field name. Use Integer for integer keys and Text for text or UUID keys. Papillon keeps native PostgreSQL UUID columns for UUID references and presents the values as text. Packages carry a UUID field as Text, the type Appian gives such a column, with a note for Papillon. New list and dashboard pages can show existing records and form pages can start existing processes. The planner checks current access at build time and creates a separate site, even for a plan containing only pages.

Papillon stores the record header background color in a `<?papillon-record-color #384659?>` processing instruction inside `recordTypeHaul`. The matching Appian XML setting is unverified. Clearing the color removes the instruction. Generated forms, record views and actions use the usual interface, record type and process model objects. See [Generate forms and a summary](DATA.md#generate-forms-and-a-summary). These exports have not been tested in Appian.

Generated Create models on tables with user-supplied keys use a Papillon Write Records input, `PapillonInsertOnly`, to prevent an existing key from updating a row. Generated Update actions pass `papillonOriginal` in their context. Papillon checks visible base fields under a row lock on submit. New form submissions also keep the opening values in process state. Write Records checks the row again under lock after waits and on retries. Processes already waiting without a snapshot cannot make this check. Keep the context and variable together when editing the action. Direct process starts bypass this form check. Existing models need no regeneration if they already pass `papillonOriginal`.

Record-backed dropdowns, multiple dropdowns, radio buttons and checkboxes offer the first 5,000 rows in source sort order, including in portals. Search filters loaded labels in the browser. With `searchDisplay: "AUTO"` it appears above 11 choices. Saved selections outside the limit appear only if the same filters and current permissions still allow them. Saves accept only offered keys. Data Preview searches and pages through related keys beyond 5,000. Decimal and Date choices use the same typed values for display and submission.

## Deliberate differences

- **Database constraints.** Papillon can carry required fields, foreign keys and conditional field requirements in a `papillon-constraints` XML processing instruction on record types. It adds these after creating the tables. Reimport does not drop or replace existing constraints. Papillon exports retain the instruction, not executable SQL. It is not an Appian feature: arrange equivalent constraints in the target database before using an export outside Papillon.
- **Its own look.** Workbench follows the layout and workflow of Appian Designer, so skills carry over. The artwork, colours, icons and help text are Papillon's own.
- **User filters** on a field or an expression (`a!recordFilterList`) appear above record lists and narrow them. Field filters use the record type’s default expression. For `a!recordFilterList`, `defaultOption` matches option names. Date and DateTime fields offer inclusive From and To dates. An `a!recordFilterDateRange` expression can set either or both with `defaultFrom` and `defaultTo`. Clearing a default lasts for that screen. CSV and Excel downloads use the screen’s filters.
- **Record-level security** reads active recordRowLevelSecurityCfg grants for groups, everyone and User fields. Data grants may allow all or compare a local field to a literal (integer, boolean or text). Conditions within one grant must all hold. Any matching grant permits the row. Disabled grants do not contribute. If the policy cannot be read completely or has no active grants, only administrators see records. Check the import warnings and review Record-Level Security in Workbench. Reimport older packages to load previously unreadable rules.
- **Separate plug-in and admin console attachments are refused**. Papillon can carry selected admin console settings inside the package ZIP (see below). PostgreSQL migrations use the Papillon package convention in OPERATIONS.md or ordered databaseScripts attachments. The v3 databaseScriptsFileName archive format is unsupported.
- **Integrations can't call private addresses** unless `integrations.allow-local` is on.
- **Admin history.** Email, Processes, Background jobs, Deployments, Design changes and Sign-ins search retained rows before showing 50 at a time. Use **Show older** and **Show newer**. Jobs are newest first by ID. Deployments use time and ID together. Sign-in searches use the displayed account name. Design changes excludes sign-ins. Back restores the submitted search and page for Processes and Design changes for the same account. Opening either list from the menu starts a fresh search.
- **Back on a shared task** restores it to the person who went back without a new assignment email to the group. Returning it to the group later still follows the step and user email settings.
- Admin lists show each row as a labelled card on screens up to 540 CSS pixels wide.
- Admin identifies invalid holiday lines, missing processes, invalid component ZIPs and the Run as field for incoming mail. When saving process.alerts, literal recipients must be active users or existing groups. Expressions are parsed on save and evaluated when an alert fires.
- Business calendar and Branding ask before leaving or reloading with unsaved edits. Shared dialogs ask before Escape or browser navigation discards edited text. Explicit Cancel still closes the dialog.
- With no server.url, task notifications omit the link. Overview and Checkup warn on the node serving the request.
- **Email is held** until a mail server is set. Set smtp.host in PAPILLON_HOME/conf/custom.properties or PAPILLON_SMTP_HOST and restart Papillon. Admin console → Email then offers to send held mail. Queued messages show the latest job error and retry time or when retries have stopped. Overview counts delivery problems using the same criteria as Checkup.
- **Sign-in.** OpenID Connect, SAML and LDAP support authentication groups, account creation and group synchronisation. Groups are matched by name, where Appian matches a group type attribute. SAML requires an SP-initiated sign-in with a signed assertion. See [the supported profile](SSO.md#saml-20). Wrong directory passwords count towards Papillon's lockout too.

## Assumptions

An exported XOR gateway can have a rule with destination `-1`. The meaning of this sentinel is unverified. When there is just one rule and two paths, one explicitly the default and the other going directly to an end node, Papillon follows the end path on a match. Import and `check` flag this choice for review. Other matches with an unset destination pause the process. Confirm the intended destination before deployment.

### Scheduled starts, alerts and monitoring

The process XML writer lives in `crates/process/src/model.rs`. We inferred the start format from intermediate timers. A `core.0` node carries `pre-triggers/timer-trigger/schedule` with absolute and recurring flags, a local ISO `dateTimeExpr`, `timeZone` and `businessCalendar`. Papillon uses a `papillonRecurrence` child for the repeat unit, interval, ISO weekdays (Monday is 1) and month day. Only this marked format activates a start schedule. An unrecognized timer in a foreign package does not automatically launch processes.

An in-place process upgrade checks waiting steps, quick tasks and pending joins. Even with the same incoming connections, an upgrade is refused if a partial join has no remaining route for a missing input. This check allows every possible decision and exception. It cannot predict which path a rule will take.

A scheduled start needs an existing local time. A missing time on a later calendar occurrence moves forward by the clock change, including 30 minutes on Lord Howe. A repeated local time uses the earlier instant. Minutes and hours measure elapsed time and can pass through both copies of an hour. Daily, weekly and monthly schedules keep the local clock. A missing month day is skipped. The business calendar filters dates in its own zone, including holidays, without changing the cadence.

Relative timers, task deadlines, exceptions, escalations and step repeats use the start schedule’s zone or, for other starts, the initiator’s zone at launch. Older instances without a saved zone take the initiator’s current zone on first advance (GMT for an unavailable account). Whole months advance to the same day in the destination month, clamped to its last day. For example, one month from 31 January 2024 reaches 29 February and the next one-month wait reaches 29 March. Two months in a single wait reach 31 March. Whole days (including weeks) follow months, keeping local clock time with the same gap and overlap rules as recurring starts. Fractional months and days (30 days per month, 24 hours per day), hours, minutes and seconds then add elapsed time. Existing queued deadlines stay in place.

Monitor repairs accept active usernames and group, document and folder IDs as JSON strings, including lists. Papillon checks access to documents and folders and stores typed references.

In Observatory, **Analyze year** combines a calendar year. For a custom range longer than 92 days, choose **Analyze** and then **Combine dates**. The browser reads one page at a time and shows progress. Cancel stops fetching pages and discards partial results. A query already running on the server may finish. Each page covers up to 92 UTC days and has its own limits, including 50,000 matching processes. The API rejects wider requests.

Combined reports and CSV downloads add counts across the range and group volume by UTC month, including only selected days in partial months. Means are weighted by timed sample counts. Percentiles cannot be reconstructed from page statistics. Choose **View by page** for medians, P90, individual processes and AI assessments. Each page has its own database snapshot, so live changes can affect results during a long analysis.

Observatory and CSV group steps and routes by recorded model version. Missing historical names fall back to step IDs. In-place upgrades have one version per process, with no per-visit version history.

Observatory counts final user and group assignments from newly archived processes. Shared tasks count once in totals. Older archives lack this history.

Observatory marks timing rollover in live and archived process history. Reports and CSV warn when older samples have dropped out of the 500 most recent timed visits per process. Visit totals still include earlier completions.

Under `pm/papillonAlerts`, recipients use the same assignee elements as tasks. The environment default, queued jobs, notifications and instance repairs stay in the database. These extensions round-trip within Papillon. Neither the recurrence fields nor the alert format has been verified against a real Appian export or importer.


We couldn't confirm these. If one is wrong, please open an issue with an example.

- `&` binds more loosely than `+` and more tightly than comparisons.
- Comparing with null: `null = null` is true, and ordering against null is false.
- A query parameter missing from a Web API request reads as null.
- A filter with a null value and no `applyWhen` is an error.
- OR gateways and steps with several incoming paths have **General → Incoming flows**. Existing models run once per arrival. **Wait for all paths** consumes one arrival from every incoming step before running. Monitor marks a process **Stuck** when a required arrival can no longer reach the join. It stays active for repair. **Run on the first arrival** runs once for each round and ignores later arrivals for that round. Each predecessor’s nth arrival belongs to round n. AND and complex gateways keep their fixed wait for all. The setting uses Papillon’s own `papillonJoin` XML extension.
- Field security also applies to live expression-rule records. Record lists, views, queries and downloads receive only visible fields. Hidden filters match all rows and hidden sort keys are skipped before the source runs. For restricted readers, use explicit visible search fields. Papillon withholds unrestricted searchText because the rule could search hidden values. This protection applies to the record type. The rule itself must enforce any restrictions needed when called directly. Relationships to rule sources and additional row restrictions remain unsupported.
- Record-level security rules made in Papillon are kept in a `papillon-row-security` processing instruction. These override native grants without rewriting their XML. Clearing the override restores the imported policy. Each rule names groups (or everyone) and an optional filter worked out for each person; people see the records of every rule that applies to them, through relationships too. Administrators see every record.
- Versions compares role grants for objects whose current Security dialog lists roles. The server checks present viewing rights for both versions. Inherited roles show the parent ID. Changes inside the parent or group membership require a separate review. Only administrators see historical group administrators.
- A process model's draft (Save Draft in the modeler) stays in Papillon's database and isn't exported; an export has the published version.
- `a!queryProcessAnalytics` returns tasks assigned to the person or their groups, or processes started by the person (all processes for administrators). Process reports use `pp!` and `pv!`. Task reports also have `tp!`. Open processes are active or paused. In Workbench, date ranges apply to start and end times for processes or received and completed times for tasks. Clear the open-only checkbox to filter by completion. Dates include the entire UTC day. Saved dates, column filters and query filters all apply before paging, including beyond row 5,000. All reports reject more than 50,000 candidates before column filters, sorting and paging. Narrow the report by date, model or process ID. The process option and saved filters use Papillon XML extensions. Imported Appian filter and context settings are unverified.
- Use a!querySelection to project and rename report columns. Use a!queryAggregation to group filtered rows before paging. COUNT, DISTINCT_COUNT, SUM, AVG, MIN and MAX use report column names like c0. Choose distinct aliases and sort by a selected field or alias. Grouped results count groups and omit individual identifiers. On both report types, `contextProcessIds` accepts a process ID or list of IDs. These narrow the visible results alongside model and date filters. On a task report, pass `contextUsers` as usernames or User values and `contextGroups` as group UUIDs or Group values. For example, `a!queryProcessAnalytics(report: cons!REVIEWS, contextUsers: {"ana", "ben"})` includes the selected users’ owned, assigned and shared tasks. A group selects tasks assigned to that group only. Combined selections are a union without duplicate rows. Empty contexts keep the caller’s own view, even for an administrator.
- Supervisors may select active direct reports and groups those reports belong to, including nested and rule memberships. Administrators may select any active user or existing group. An unauthorized target fails the whole query. The caller still needs report access. Contexts do not change who evaluates the columns or who can act on a task.
- Within one `a!writeRecords` call, repeated keys are applied in order. An omitted field keeps its stored value. An explicit null clears it. Concurrent saves can overwrite the same field, but updates to separate fields survive. A nonempty numeric input that would cast to null fails the write or key deletion. Failed calls roll back related rows and events too. PostgreSQL sequences can still skip numbers.
- Row security decides what people see, not what they may change. As in Appian, `a!writeRecords`, `a!deleteRecords` and the Write Records steps need only viewer rights on the record type, so a form or process can write a row its user can't open. Check who may change a row in the form, the process or a database constraint. Design guidance warns about interfaces, rules, web APIs and process models that write records and use a record type with row rules.
- Custom record fields retain a write-time snapshot in `cf_<field>`. Record queries also recalculate expressions calling `today()` or `now()` directly or through expression rules and other custom fields on the row, using one clock reading per query, including related rows. Use row values and pure functions. Database queries, integrations and calendar lookups are unavailable during this calculation. Inputs are recalculated before their dependents. Static references are followed once per walk. A dynamically chosen field can be missed. Live fields blocked by a dependency cycle keep the snapshot from the last save. Filters, sorting, grouping, measures, relationships and exports use the current values for up to 100,000 candidate records of each type. Above that, or when working them out takes more than 15 seconds or 16 MiB, they use the snapshot from the last save, and so does a row whose calculation fails while reading, for example because a rule it calls queries records. Data store queries and direct SQL always see the snapshot. Search skips these fields.
- Row rules on such a field never use the snapshot. A record whose value can't be worked out stays hidden, and a related record in that state stops the query with an error. A rule can work out at most 100,000 records of a type. Larger lists are refused. For rules and ordinary calculations, the query first narrows candidates with required filters on stored fields and search text. A mixed OR or NAND stays intact. Related lookups that can need other rows do not use the parent filter. The native server streams candidates in batches of up to 256. All fields and record types in one query share a 15-second calculation deadline, including related pages. SQL lookups share 16 MiB of current values. Checks between evaluations cannot interrupt a running database call or expression. A node allows one such query per four regular pool connections (rounded down, minimum one). After waiting 75 milliseconds for a slot, ordinary fields use saved values. A row rule waits up to two seconds, then reports that calculations are busy and asks you to try again. Exceeding the budget during a rule stops the query. For large tables, use a stored field and a date filter in the rule instead.
- One request loads at most 50,000 related records for each relationship. More is an error, so that totals are never quietly short. Ask for fewer records at a time or query the related type directly.
- A custom record field whose whole expression is one `a!measure()` over a relationship is worked out by the database on every read and never stored. Lists can filter, sort and group by it. It counts only the related records the reader may see. It must measure a stored field one relationship away.
- A data type without `@Table` uses its own name in lower case. When only a record type over the same name without underscores exists (`ab_item` and `abitem`), the data type uses that record type's table and columns. Earlier versions of Papillon made two tables here: forms wrote to one and lists read the other. After upgrading, copy any rows you need from the table with underscores.
- A decision with one output returns that output's value, and one with several returns a map. The hit policy Rule Order returns a list. Versions before this returned a map every time, so an expression that read the single output by name must now use the result directly.
- A map passed to a custom data type input becomes a value of that type: field names match without case, values are converted to the declared types and missing fields are null.
- Record actions and views set up with guided security keep their groups and simple conditions on import, on top of any visibility expression. A setting Papillon can't read hides the action or view from everyone until a designer gives it a visibility expression. An action's security controls the action. Anyone who may view its process model can still start that model directly, so limit the model too.
- **Start and repeat** in a step holds what Appian spreads over its Scheduling, Other and General settings. A step can wait before it starts, for a while or until a date; restarting it from Monitor starts it at once. Choose a delay or a date for the first run, then set a repeat interval. The total includes the first run. A date limit is fixed on arrival and a stop condition is checked before each run. Each run follows its own outgoing flows and may overlap earlier runs. The next interval starts when the worker wakes, with no catch-up burst. A terminating end or cancellation stops the schedule. Papillon writes the interval and limit in `papillonRepeat`. A recurring step from an Appian package runs once, with an import warning: how Appian writes the end of the schedule is unknown, and the step could otherwise repeat forever. Set the interval and the end under Start and repeat. Existing waits finish as before. Repeated steps move on when every instance is done, after the first, after a number of them or after each one, and the others stay open. If the flow comes back to a step that is still open, it can start another time, leave the open one, or replace it.
- Mark a user input step **Quick task** on General. Reaching it makes it available and immediately follows its normal outgoing flows. Eligible users can start private copies from Home or process details while the process is active. The server checks the current task or lane assignment on every launch. Submitting a copy saves outputs without following the outgoing flows again. The starter can choose **Cancel task** and confirm while the copy is open, still assigned to them and they remain eligible to start it. Cancellation records task-cancel in the audit log and discards the copy without saving outputs or advancing the process. If submission and cancellation race, the first to commit wins. Open copies close when the process ends. Scheduled starts and multiple instances are separate options incompatible with quick tasks. The XML flag is `papillonQuickTask`.
- Task priority is High, Normal or Low, and an escalation can raise, lower or set it. `tp!priority` is the name inside a step and the code (0, 1, 2) in process reports. Exports seen so far only hold 1 for Normal and 2 for "every instance"; the other codes follow the order of the choices in Appian's documentation. Set `pp!priority` in Process properties → General. Tasks use it unless Assignment sets a priority, including an explicit Normal. In older High or Low packages without `papillonInheritPriority`, tasks with no priority keep Normal. Choose Process priority under Assignment to opt them in. Task forms can use `pp!name`, `pp!starttime`, `pp!priority` and `pm!name`. `pp!name` is the name of the process, not of its model.
- Leaving a task or a start form asks first once something was entered that wasn't submitted, as in Appian. That includes reassigning the task, the browser's Back button and closing the tab. Opening a form without entering anything never asks, and neither do records, reports and other pages.
- **Let people step back to this task** on a task shows a Go back button on the next task of the chain, for whoever finished the first one. It opens the earlier form again with what was typed there. What the steps between did stays done, and they run again when the form is submitted again. Appian's documentation doesn't say what it does with those steps.
- A task's escalations are written in Papillon's own form inside `<escalations>`: no export with one was available. An escalation can send a process message alongside its other actions. The `papillonSendMessage` fields are expressions evaluated when the escalation fires. Delivery, permissions and message starts use Send Message. A task's deadline uses Appian's `<deadline>` element, reading units 0, 1 and 2 as minutes, hours and days, which is unconfirmed.
- Exceptions on tasks, timers, message waits and synchronous subprocesses follow the earliest deadline. A subprocess that takes too long is cancelled with its tasks. A terminating end does the same to subprocesses still running, and cancelling only a subprocess stops its parent's step with an error. Repeated tasks support parallel and sequential execution. An exception ends that batch. A terminating end clears pending joins and tokens. Late deliveries to retired tokens have no effect. Compare the scheduling and merge behavior with real exports.
- Activity chaining follows up to 50 consecutive marked connections through gateways and unattended steps to a private task for the person who submitted the form. XOR and OR follow the selected connection, including a marked default. Taking multiple branches or an unmarked connection stops automatic navigation. Site pages and action dialogs show the next form in place.
- Page groups in a site are written as pages inside a page. No public export has one, so Appian may expect something else.
- Navigation bar styles `STYLE1`, `STYLE2` and `STYLE3` are taken to be Helium, Mercury and Oxygen, in that order. Only `STYLE1` appears in the exports we found.
- Decisions Workbench writes name comparisons `NOT_EQUALS`, `LESS_THAN` and so on. The exports we found used only a few of them.
- The order and spelling of settings in new objects follow public exports. Appian may want some that we leave out.

### Business calendar

Omit the last argument for Default, or pass a calendar name, for example <code>caladdhours(now(), 2, "Paris")</code>. Names are case-insensitive. Unknown names raise an error. Dates keep their calendar date. Date and Time inputs use the calendar’s wall clock, including for counting hours. Results return to UTC. A repeated local time uses its first occurrence and a skipped result time raises an error. These conventions have not been checked against a running Appian environment.

- `calisworkday` checks weekdays and holidays. `calisworktime` includes opening time and excludes closing time.
- `calworkdays` counts both dates. `calworkhours` adds up working time before truncating to whole hours. Reversing either range negates the result.
- `caladddays` shifts by whole working days, skipping the starting day. A Date stays a Date. A Date and Time keeps its time where possible, moving forward to opening time when outside working hours.
- `caladdhours` accepts fractional and negative hours. An interval that ends exactly at closing time returns that time. The next positive increment starts at the next opening.
- `workday` and `networkdays` keep their own weekend and holiday rules.

## Sources

Behaviour comes from Appian's public documentation at docs.appian.com, read in December 2026 and described here in our own words, and from the structure of public exports. Main pages (under `/suite/help/26.9/`):
[Expressions](https://docs.appian.com/suite/help/26.9/Expressions.html),
[parts of an expression](https://docs.appian.com/suite/help/26.9/parts-of-an-expression.html),
[functions](https://docs.appian.com/suite/help/26.9/Appian_Functions.html),
[casting](https://docs.appian.com/suite/help/26.9/Casting.html),
[null handling](https://docs.appian.com/suite/help/26.9/null-handling.html),
[data types](https://docs.appian.com/suite/help/26.9/Appian_Data_Types.html),
[local variables](https://docs.appian.com/suite/help/26.9/Local_Variables.html),
[interface components](https://docs.appian.com/suite/help/26.9/SAIL_Components.html),
[record types](https://docs.appian.com/suite/help/26.9/Record_Type_Object.html),
[process models](https://docs.appian.com/suite/help/26.9/Process_Model_Object.html),
[smart services](https://docs.appian.com/suite/help/26.9/Smart_Services.html),
[sites](https://docs.appian.com/suite/help/26.9/Sites.html),
[Web APIs](https://docs.appian.com/suite/help/26.9/Web_APIs.html),
[deployment API](https://docs.appian.com/suite/help/26.9/Deployment_Rest_API.html).
Appian's self-managed installation guides wouldn't load, so `configure`, `doctor`, `topology.xml` and the rest are Papillon's own design, based on general knowledge of how such platforms are run.

### Translation sets

In Workbench, choose **New → Translation Set**. Add locales and strings, then choose the default locale. Each key needs text in the default column. In the account menu, **Language** sets a preferred locale such as `fr_CA`. Missing or blank translations use the set default. Locale matching ignores case and treats hyphens and underscores alike.

Use `translation!Messages.hello` for a named string or `a!translationText(translationSet: "Messages", key: "hello")` for a dynamic lookup. The latter also works with spaces in names. Papillon versions the strings with their set and writes separate XML files under `translationSet/` and `translationString/`. The XML layout and stored references are provisional. Round trips have only been tested with synthetic packages.

### Choices, tabs and record links

- [Card choices](https://docs.appian.com/suite/help/26.12/card-choices-component.html) evaluate a tile or bar template per sorted row. Use stable IDs. The server checks that the selected IDs still appear in visible cards and rejects duplicates and excessive selections. A maximum of one gives a scalar. Multiple selections give a list. Record sources use the first 5,000 choices. A data subset supplies its current page.
- Custom pickers support `selectedLinks` and `selectedTooltips`, including in read-only fields. Record pickers can hide record links. User record links can open in a new tab. Papillon has only a summary view for users.

- [Checkboxes](https://docs.appian.com/suite/help/26.12/Checkbox_Component.html) and [radio buttons](https://docs.appian.com/suite/help/26.12/Radio_Button_Component.html) place the control before the label for STANDARD and after it for CARDS. Set `choicePosition` to START or END to override that order. [Toggles](https://docs.appian.com/suite/help/26.12/Toggle_Component.html) support the same positions. Papillon also allows cards on toggles.
- [Tabs](https://docs.appian.com/suite/help/26.12/Tab_Layout.html) use one-based positions among visible tabs, or IDs when every visible tab has one. Bind `selectedTab` and `selectedTabSaveInto` to the same variable to keep the active tab across updates. A missing selection falls back to the first visible tab.
- [Record links](https://docs.appian.com/suite/help/26.12/Record_Link_Component.html) accept SAME_PAGE or a site page reference in `targetLocation`. Papillon also accepts TEMPO for the records area. An unavailable target leaves a plain label.

### Grids

- Both grids support `rowHeader`, the one-based visible column number after excluding the selection checkbox. The cell uses a row header for screen readers. `shadeAlternateRows` defaults to true on [editable grids](https://docs.appian.com/suite/help/26.12/Editable_Grid_Component.html) and false on [read-only grids](https://docs.appian.com/suite/help/26.12/Paging_Grid_Component.html).
- Set `selectable` and `selectionRequired` to require a selection at validation. A read-only grid can supply `selectionRequiredMessage`. Editable grids use row IDs, falling back to visible positions. Set `selectionDisabled` on the grid or an [individual row](https://docs.appian.com/suite/help/26.12/Grid_Row_Component.html) to lock selection. The server checks changes too.
- Read-only grids show column help beside the heading. `openActionsIn` accepts DIALOG (default), SAME_TAB or NEW_TAB. A new tab relies on the original screen staying open.
- With `showSearchBox: true`, a record grid searches for the text in any of the supplied `searchFields` before paging. Without them Papillon keeps its usual record search. [Column export](https://docs.appian.com/suite/help/26.12/Grid_Column_Component.html) follows visibility unless `exportWhen` overrides it. Hiding a column is not access control.
- Read-only grids apply `secondarySorts` after initial or clicked sorts. For manual paging, the grid sends all sorts through `pagingSaveInto`. The query must apply them before paging. `todatasubset()` applies every key in order before paging and keeps the input order for ties. `disableRowSelectionWhen` evaluates for each displayed `fv!row`. The server accepts a disabled key only if already selected. `showSelectionCount: true` counts selections across pages. SHORT, MEDIUM and TALL grids keep headers visible while scrolling. AUTO grows with the rows.
- [Read-only grids](https://docs.appian.com/suite/help/26.10/Paging_Grid_Component.html) show Refresh by default with a record type or `a!recordData()`. Set `showRefreshButton: false` to hide it. List data ignores this option. Papillon reevaluates the screen with the current grid page, sort and filters.
- **Manage filters** saves searches and filter choices on the signed-in account. Choose one default per grid. The first visit imports that grid’s browser presets. A conflicting name or a failed import leaves the browser copy in place. Rename the account preset or clear space and reload. Limits are 10 presets and 32 KiB per grid, across 100 grids per account. Portals and designer previews skip saved filters.

### Charts, KPIs and browsers

- [Area charts](https://docs.appian.com/suite/help/26.12/Area_Chart_Component.html) default to NORMAL stacking. [Bars](https://docs.appian.com/suite/help/26.12/Bar_Chart_Component.html) and [columns](https://docs.appian.com/suite/help/26.12/Column_Chart_Component.html) default to NONE. PERCENT_TO_TOTAL divides each value by the sum of absolute values in its category. Positive and negative values stack separately.
- [Line](https://docs.appian.com/suite/help/26.12/Line_Chart_Component.html) and area charts leave gaps unless `connectNulls` is true. Set `xAxisStyle` or `yAxisStyle` to NONE to hide category or value labels. MINIMAL keeps value labels and the zero line. Fractional ticks require `allowDecimalAxisLabels`.
- [Chart configs](https://docs.appian.com/suite/help/26.12/Line_Chart_Config_Component.html) with `showIntervalsWithNoData` fill gaps between the first and last group for date, month, month-of-year and year intervals, including those chosen by AUTO. The limit is 5,000 intervals. Sub-day groupings are unavailable.
- Pie `seriesLabelStyle` accepts ON_CHART, LEGEND or NONE. For existing interfaces Papillon keeps the legend when omitted. Appian defaults to ON_CHART.
- [Pie charts](https://docs.appian.com/suite/help/26.12/Pie_Chart_Component.html) default to `PIE`. Set `style: "DONUT"` for a ring. With `showAsPercentage: true`, the legend, tooltips and optional slice labels show shares of the visible total. Papillon uses nonnegative weights, rounds to at most two decimal places and draws no slices for a zero total. The default [RAINFOREST scheme](https://docs.appian.com/suite/help/26.10/Chart_Color_Scheme.html) uses five blue-to-green shades. The shades and ring width are approximations. Explicit series colors take precedence.
- [KPIs](https://docs.appian.com/suite/help/26.12/KPI_Component.html) accept numeric values or record measures. A record source without a primary measure shows its count. Papillon treats AUTO as percentage change against a nonzero comparison and difference at zero. Explicit percentage at zero omits the trend. Custom trend formats receive percentage points or the difference as `fv!value`. The three templates, stamps, colors, text emphasis, sizes and trend icons are approximations.
- `link` on a chart's config runs for the point someone chooses. `fv!selection` holds that point's groupings and measures by alias. Charts with more than 1,000 points have no links.
- A config without measures counts the records in each group.
- A date grouping with `interval: "AUTO"` uses days up to 31 days apart, months up to four years and years beyond that. Appian doesn't publish its own limits.

The scatter chart accepts a record grouping and two axis measures, or a list of
maps with numeric `x`, `y` and optional `label` and `series`. Use `referenceLines`
with `a!chartReferenceLine` to mark Y-axis thresholds. Set a person's
supervisor under Admin → Users → Change. The organisation chart shows the
selected user, their supervisor (or all ancestors) and direct reports.
Set `showTotalCounts` to true to count indirect reports as well.
Hierarchy browsers evaluate node configurations and child values with
`fv!nodeValue`. Bind `pathValue` and `pathSaveInto` to the same variable to
navigate. The columns browser also supports single selection.

The document, folder, and document and folder browsers list a folder's contents, and the user, group, and user and
group browsers a group's direct members, a column at a time. Folders and groups come first, then names in order. People
see only the folders and documents they can already open. When a click changes both, the path or navigation folder saves
before the selection. A second click on a selected person or group clears it, and `readOnly` still lets people look
around. As in Appian, they don't work in portals, and a `pathValue` that skips a membership is an error. Papillon lists
the first 500 entries of a folder or group and says when there are more. A `navigationValue` outside the root folder is
ignored. Appian's documentation doesn't say what it does with one.

### Site navigation

Site interface pages expose the page title as a visually hidden level-one heading when the interface supplies none. Unlabelled action and selection columns have screen reader labels. A grid column without a label announces its column number.

Use Add Page Group to organise pages. Each group can contain ten pages or groups.
Moving a page keeps its address. Header menus open one level at a time. The
sidebar expands the path to the current page. Set Display Name under
Configurations and Browser Icon under Navigation Bar. Choose an image
document the site's viewers can read.

Select Hide from navigation on a page to leave it out of menus and the
default landing page selection. Its address still works and the site API
includes it under `unlisted`. This is a Papillon XML extension
(`papillonHideFromNav`). Use Visibility and object permissions to limit access.

### Site visibility

Use Visibility in the page or page group dialog. An empty rule shows the
page. A false result or evaluation error hides it, including links into a
hidden group. Opening a page and submitting an event check the current
viewer again. Protect the underlying objects separately if they can be reached
outside the site.

### Values from the address

A site page that shows an interface fills its rule inputs from the address's
query string, by name, ignoring case. For example
`/suite/sites/shop/page/product?id=12` gives an `id` input the value 12. Text,
Integer, Decimal, Boolean (`true` or `false`), Date (`2026-12-16`) Time (`09:37:00`), DateTime (RFC 3339) and User
inputs are filled; a value that doesn't fit its input's type is left out, and
so are lists and other types. Treat these values like anything else a visitor
types: check them before acting on them. Portal pages, open to the public,
fill only the inputs each page lists (see OPERATIONS.md).

### Site branding

Select Ocean, Grove, Plum or Slate under Branding to preview the header,
accent and page background together. This replaces those three expressions.
Undo restores all three in one step. Packages store the individual colours,
so you can customise them and keep the same navigation layout.

In Workbench, use Display name expression and Test to try a name such as
`"Welcome " & loggedInUser()`. Home and the site evaluate it for the viewer.
Blank results and errors fall back to the object name. Use fixed name starts
again from that name. The branding preview uses the object name for dynamic
names. Colour expressions should return a six-digit hex colour. Workbench shows
errors for the saved expressions as evaluated for your account. Each node caches
results for up to 30 seconds per site and viewer. Design changes, language and
group changes take effect on the next request. Page visibility is checked each time.

Page title case applies to navigation, including group menus. The account
menu can offer a profile, settings and a Home link. These options only change
that site's menu. Loading bar and page background colours, page title case
and account menu options use Papillon XML extensions. Their interchange with
Appian has not been tested.

### Admin console settings in packages

Administrators can select **Branding and logo**, **Business calendars**,
**CSS profiles and default** and **Saved settings** when creating or editing
a package. Export reads the current values. A package can contain settings
alone. Only an administrator can download one that includes settings.
For deployment API exports, supply `adminConsoleSettings` as a list of
`branding`, `calendars`, `css-profiles`, `settings` or individual editable
Settings page names. Omit it for an ordinary export. In the CLI, repeat
`--admin-console-setting` with each selection on `papillon deploy export`.
Use `papillon deploy inspect` or `papillon deploy compare --package` to
review the values on the destination.

Branding replaces the destination logo, including clearing it when absent.
The complete CSS profile list replaces the local list. Calendars update by
name and leave other calendars alone. Settings includes only saved editable
database values. Server overrides are left out on export. A file or
environment override here or on another live node skips the incoming
setting with a warning. Credentials, account data, roles and sign-in
providers are outside this format.

Inspect the ZIP before importing. The inspection, comparison and the
approval page show current and incoming values. If a current value changes
after the approval page opened, approving asks the reviewer to look again. Logos are
identified by their hashes. Imports validate and audit console changes.
A repeat import skips unchanged settings, including the local CSS revision.
An invalid value fails that setting by name. Other valid items can import.
Duplicate setting names or malformed XML stop the package. If the package
includes SQL, setting errors stop deployment before the scripts run.
The ZIP entry `content/papillon-admin-console-settings.xml` is a Papillon
extension. Older Papillon readers report an unknown
`papillonAdminConsoleSettings` object. Appian interchange and separate
`adminConsoleSettingsFileName` attachments are unsupported.

### CSS profiles

In **Admin console → CSS profiles**, create a named profile. Choose a local
typeface and base text size, heading and field label weights, and colours
for headings, labels, help and links. Leave an option blank to inherit it.
Check contrast against the backgrounds in your interfaces. Explicit
component colours take precedence. Raw stylesheets and web fonts are
unsupported.

Choose a profile under **Branding** in a site or portal. A blank selection
follows the current environment default, including on existing pages.
Changes take effect on reload. The site editor previews the selected style.
The package stores the exact name in a Papillon `cssProfile` element.
Include CSS profiles in the package or create the profile separately. A missing name is
marked in Workbench and uses plain Papillon styling until restored.
Interchange with Appian has not been tested.

### Interface layout

Columns share available space by weight (`1X` through `10X`) after fixed
widths. By default columns stack at page widths up to 480 pixels and
side-by-side items stay in a row. Pick the page widths for either layout
under Stack when, or set `stackWhen` to a list of width names or `"NEVER"`.
A header content layout spans its page, with separate body width and padding.
Forms and wizards accept `a!headerTemplateFull`, `a!headerTemplateImage`,
`a!headerTemplateSimple` and `a!sidebarTemplate` (also `a!headerTemplateSidebar`).
The sidebar moves above the form at 768 pixels or less. Its image hides
while `additionalContents` and vertical wizard steps remain available.
Vertical wizard styles (the default with a sidebar) place the steps
before any additional content. Papillon uses the same step markers for
dot, line and chevron styles.
Named sizes, padding, shapes and colours
use Papillon's own measurements and palette. An explicit margin below
replaces the usual gap before the next component.

Panes accept padding, background colours and optional dividers.
Cards support tooltips, decorative bars, border colours, shadows, heights and background
styles. Use `backgroundMedia` on a billboard for a cover image. Rich text
supports inline images and combined text styles. Image fields accept web
and document images, including linked images and circular avatars. Visitors
still need permission to read a document. Use a public web image for an
anonymous portal.

### Documents and icons

[Document Viewer](https://docs.appian.com/suite/help/26.12/Document_Viewer_Component.html) shows a file card with a download link.
For PDFs it passes a positive `initialPageDisplay` and an encoded `highlightedText` search to the browser. Page jumps and highlighting depend on the PDF reader. A disabled viewer blocks interaction and hides the download link. PDF, common raster
images and plain text can open inline. Markdown, JSON and logs
display as plain text. XLSX, CSV and TSV files up to 16 MiB show their first 200 rows and
50 columns as a table, one visible sheet at a time, with the values Excel last saved
(no formulas are run). Charts, colors and merged cells aren't drawn.

DOCX previews show the first referenced header (including a system marking), headings,
paragraphs, direct bold and italic formatting, simple lists, tables and lines for explicit
page breaks. Limits are 16 MiB uploaded, 32 MiB unpacked, 2,048 archive entries,
2,000 blocks (including paragraphs in cells), 20,000 text runs and 1 MiB of body text. Pictures, footers,
additional headers, text boxes, nested tables, merged cells, custom styles, exact list
numbering and page layout are omitted. Links show only their text.

PPTX previews use the same limits across the whole deck. Each visible slide
among the first 200 in presentation order gets a card with its slide number,
title, text and bullet indentation. Files without a presentation list part
use numbered slide files in numeric order. Hidden slides and speaker notes
are omitted. The viewer uses title and content placeholders and paragraph
properties. It omits pictures, master styles, exact numbering and layout.

ODT and ODP
can show an unformatted text excerpt (8 KiB). The archive must fit in
8 MiB with at most 2,048 files and the selected XML in 1 MiB and 50,000 nodes.
Other formats, including legacy Office files, have a
download card. The viewer requires the same permissions as the download.
It never sends a document to a third-party viewer.

Find icons by name in Workbench, including `file-word`, `file-excel`,
`calendar-check` and `paper-plane`. Some names such as `file-word-o`
share the same drawing. Rich text also supports names such as `file-archive`,
`arrow-circle-right`, `user-minus`, `check-square`, `money`, `calendar-plus`
and `chart-line`. In rich text, `ethernet` shares the wired network symbol,
`ruler-combined` uses the ruler and `hand-peace-o` uses the peace symbol.
`comment-slash` and `phone-alt-slash` keep the diagonal line.
Unknown names show a box with three dots. Set `altText`
for meaningful icons.
Within `a!documentImage`, common `a!iconIndicator` and `a!iconNewsEvent`
keys draw local icons, including on public portals. These are display
symbols only. There is no corresponding downloadable file.

### Message events

In the modeler, add **Receive message**, set Correlation to an expression such as `pv!ticket`, and map `ac!Body` to a process variable. **Send message** takes the receiving process model UUID, Correlation and Body. A POST Web API can use the same service.

```
a!sendMessage(
  processModel: cons!RECEIVER, correlation: http!request.queryParameters.ticket,
  body: http!request.body,
  onSuccess: a!httpResponse(statusCode: 200, body: tostring(fv!matched))
)
```

This follows [Appian's active listener behavior](https://docs.appian.com/suite/help/25.1/Java_Messaging_Service.html). Intermediate events must already be waiting in active processes, or begin to wait in the run that sends the message: a process can ask a question and then wait for the answer, even if it comes at once. Each listener takes one message. The key is compared as exact text (1–512 bytes) and evaluated when the wait begins. The sender needs model access and can address processes they started. Administrators can address all initiators. Up to 1,000 matching listeners get jobs in the sender's transaction. The body is limited to 64 KiB of stored JSON. The result (`ac!Matched` or `fv!matched`) counts jobs queued plus message starts. Delivery runs as the recipient process initiator, without any groups if that account is no longer active, and skips ended processes. A manual pause keeps the listener and delays delivery. A message already matched to a waiting listener still arrives if a parallel step fails. On **Start → Message**, enable **Start when a message arrives**. Each matching start opens a separate process in the sender’s transaction as the sender, bypassing the start form. Manual starts follow only ordinary starts. The optional Boolean filter on Start or Receive message can use `ac!Body`, `ac!Sender` and `ac!Correlation`, for example `and(ac!Correlation="orders", ac!Body.total > 100)`. Receive checks the exact key first and can also use the waiting process variables. Filters run with sender permissions at send time. Map these fields through Outputs. Message starts in one transaction are limited to 200 processes in total and 10 levels deep. A process step trying to exceed either limit fails and can be retried. The message settings use Papillon XML extensions.

**Timer or rule event** checks its Boolean conditions on entry and every 30 seconds. Any true condition or the earliest timer releases the wait. Relative timers keep their original deadline across checks.

### Links from expressions

Use `a!urlForSite('site!Shop.pages.product', a!map(id: 12))` or
`a!urlForPortal('portal!Jobs.pages.job', a!map(topic: "Sales"))`.
`a!pageLink(page: 'site!Shop.pages.product', urlParameters: a!map(id: 12))`
takes the same references and shows plain text when the person can't open the
page. Page references use the object name and page address. Parameters are plain
text in the address. Never include secrets. A portal locale travels as a
query parameter and does not change the service account's locale.
`a!urlForRecord('recordType!EQ Request', "TEMPO", {1, 2}, "summary")`
returns a list of addresses. Omit identifiers for the standalone list or
replace "TEMPO" with a site page to open records there. Links use server.url
when configured and otherwise start at /suite/. Access is checked on opening.

### Time zones

The acting user's zone supplies timezoneid(), today(), text() on datetimes and the default for gmt() and local(). datetime() constructs UTC components. local() shifts those components to wall time and gmt() reverses it. Both accept IANA zone names, numeric minutes, GMT±HH:MM and common US abbreviations. timezone() gives standard minutes east of GMT. offsetFromGMT(date, zone) includes daylight saving. Process expressions use the acting account. Relative waits use the zone saved at process start.


### Record queries

Papillon counts matching rows by default, including on an empty page past the end. Set fetchTotalCount to false to skip the SQL count and return -1. A rule-backed source still supplies a count for page validation. Start at 1 or later and use a positive batchSize or -1 for all remaining rows, subject to the 10,000-row limit per request. Record lists count matches after filtering and searching. Search treats percent and underscore literally.

Explicit ascending sorts put nulls first and descending sorts put them last. Tied records use ascending key order. In a nested logical expression, NAND negates the whole conjunction. An ordinary comparison such as `points > 2` on a null stays unknown under negation. Use `is null` to include that case.

Use distinct aliases for groupings and measures. A measure's filters apply only to its aggregate. Grouped queries count groups. Sort by alias or selected field, including a field through a to-one relationship. A negative to-many filter excludes a parent if any visible child matches the positive condition. An empty relationship passes. Sorting through a to-many relationship takes the first visible child in the requested order. Empty relationships sort as null. Group by scalar fields or fields on one shared collection path. An empty list at any depth contributes to a null group. COUNT on a parent field counts distinct parents with non-null values. SUM and AVG on parent fields are refused when grouping by items. Measures on unrelated lists are refused in that mode. COUNT, DISTINCT_COUNT, SUM, AVG, MIN and MAX can measure visible related rows across a to-many path. Query filters select parents. Measure filters on the measured collection test each item. An empty collection contributes zero to COUNT and null to SUM. These conventions have not been checked on a live Appian installation.

Related actions receive the same rv!, rp! and rf! record variables as the detail view. Their visibility, title and context can use related fields. Papillon reads the record again when opening the action. Standalone record lists expose list actions and can export their filtered rows using the screen ID.

[Record list design](DATA.md#design-record-list-columns) writes nested fields and calculated values as `a!gridColumn` arguments in `listViewTemplateExpr`. Stored field references contain the record type, each relationship and the field UUID. Papillon can reopen them. Import into Appian has not been tested.

Standalone and site record lists offer **Export Excel** beside **Export CSV**. GET `/suite/api/records/{type}/export?screen={screen}&format=xlsx` downloads the visible columns and matching rows as one worksheet. Omit format for CSV. Both use the same search, filters, order and export.max-rows limit. CSV is limited to 30 MiB including quoting and line endings. The workbook stores displayed values as text, including formula-like labels. Excel exports reject cells above 32,767 UTF-16 units and sheets above 30 MiB of row XML or 16 MiB compressed.

For custom grids, set `showExportButton: true` on a!gridField to show **Export CSV** and **Export Excel** above the grid. Use GET `/suite/api/grids/export?screen={screen}&id={componentId}&format=xlsx` with the URL-encoded grid ID from the screen response. Signed-in site pages, reports, record views, previews and open tasks support this API. Task exports recheck assignment and model version. The caller must own the screen. The server pages the grid in a private copy of the screen state. Each page uses the viewer’s current row and field permissions.

For a manually paged data subset, use the same local variable in the query and the grid. For example, pair `data: a!queryEntity(cons!PARTS, a!query(pagingInfo: local!paging), fetchTotalCount: true())` with `pagingSaveInto: local!paging`. Export starts at row one, keeps the batch size and sort, and leaves the open page unchanged. It never runs custom save expressions. If the count is unavailable or the grid cannot reach the requested page, the download stops and shows the error.

## Expressions on screens

- The last successful edit to an open screen can be retried with the same key on either node. It returns the current screen without repeating the save. A different edit based on an old revision gets HTTP 409. A failed validation leaves the revision unchanged.
- In nested `a!forEach` calls, `fv!item` and the one-based `fv!index` refer to the innermost loop, including in validations. Capture an outer value in a local before entering the inner loop. After a removal, the next render uses the remaining positions. Later saves in the same `saveInto` list can read an edit to `fv!item` or one of its fields.
- A data subset in `a!forEach` iterates over the current page in both display and save expressions. `fv!identifier` comes from the corresponding entry in identifiers, or null. Saving into `fv!item` edits the row in the local data subset. Use Write Records to persist changes.
- `a!refreshVariable(refreshOnReferencedVarChange: false, refreshOnVarChange: local!reload, value: ...)` keeps edits until the trigger value changes. A trigger expression compares its evaluated value.
- In a local variable, `refreshInterval` accepts 0.5, 1, 2, 5, 10, 30 or 60 minutes. Null disables it. The browser queues a refresh for the earliest active deadline. Background tabs can run late. The server refreshes due variables once and stores new deadlines with the screen. Editing another field leaves the deadline alone.
- `refreshAfter: "KEYPRESS"` on a text or paragraph field saves while the person types, after a short pause.
- Pickers search on the server, 25 suggestions at a time. User and group pickers keep to `groupFilter`, including nested groups, and document and folder pickers to `folderFilter`, including subfolders. Record pickers search the fields in the record title and offer previous and next pages. Choosing a suggestion rechecks its page and label. A custom picker's `suggestFunction` receives the typed text and returns `a!dataSubset()` with labels in `data` and values in `identifiers`. The browser sees only the labels. Portals offer only the custom picker.
- `refreshAfter: "RECORD_ACTION"` refreshes the variable once after a record action started on that screen submits successfully. Closing the form, failing validation, submitting with a true cancel parameter or using an ordinary process link grants no refresh. The browser asks after any chained forms close. Each screen retains the latest 20 unconsumed completions. Background process work can still be running.
- `substitute` accepts an optional one-based occurrence. `weeknum` supports Sunday (1), Monday (2) and ISO (21). `isoweeknum` returns the ISO week.
- `a!doesUserExist(username)`, `a!isUserActive(username)` and `a!doesDocumentExist(document)` check a single value. Documents must be readable. In saveInto use `a!moveDocument(document: ..., destination: ...)` for uploads and `a!createFolder(name: ..., parentFolder: ...)` for subfolders. These use the process steps’ permission checks.
- `a!fileUploadField(target: ...)` and `a!signatureField(target: ...)` file what the person uploaded when the form is submitted, as in Appian. A folder, knowledge center or record type as target receives the files. A document as target gets a new version, from one file with the same extension; it keeps its name. The person, or a portal's service account, needs Editor rights on the folder, or on the folder the document is in; otherwise the form says so and isn't submitted. Appian asks only for Viewer rights on a record type; Papillon asks for Editor.
- `a!submitUploadedFiles(onSuccess, onError, documents)` does the same without submitting the form, from the `saveInto` of a button or link. `documents` limits it to those files; ones already filed are skipped. If one file can't be filed, none are, and `fv!error.message` in `onError` says why. After a new version, the field still holds the uploaded copy, not the document it replaced.
- `papillon check`, imports and Health Check list settings on interface components that Papillon doesn't use, such as a misspelled one: "sets glow on a!textField(), which has no effect here". The page shows the component without it.
- Buttons and submit links with `confirmHeader` or `confirmMessage` ask in a dialog on the page. Set the answers with `confirmButtonLabel` (Yes) and `cancelButtonLabel` (No), and `confirmButtonStyle: "DESTRUCTIVE"` for a red one. `skipValidation: true` on a submit link submits without checking the form.
- Forms and wizards take `isTitleBarFixed`, `showTitleBarDivider`, `isButtonFooterFixed` and `showButtonDivider`. Papillon draws the line above the buttons unless it is false. Wizard steps show their label as a heading unless `showStepHeadings` is false. [Forms](https://docs.appian.com/suite/help/26.12/Form_Layout.html) and [wizards](https://docs.appian.com/suite/help/26.12/Wizard_Layout.html) focus the first editable input on entry and wizard navigation unless `focusOnFirstInput` is false or `skipAutoFocus` is true. Pane and header content layouts accept this as an opt-in extension. Refreshes and Designer previews never request initial focus.
- People can take an uploaded file off a form again before submitting.
- `a!styledTextEditorField` is an editor with a toolbar for bold, italic, underline, strikethrough, lists and links. List others in `allowedFormats`: subscript, superscript and alignment. `COLOR_FORMAT` and `TABLE` have no buttons, but colours and tables already in the text or pasted in are kept. The value is HTML. The server removes everything except formatting from what people send, and a read-only editor shows only formatting whatever the value holds. `sizeLimit` counts the HTML.
- `helpTooltip` shows a help icon beside a visible label. `a!sectionLayout` takes `labelSize`, `labelHeadingTag` and `divider`, and shows its own `validations`. `a!validationMessage(validateAfter: "SUBMIT")` waits until the form is submitted or a wizard's Next is pressed.
- [Upload](https://docs.appian.com/suite/help/26.12/File_Upload_Component.html) and [signature](https://docs.appian.com/suite/help/26.12/Signature_Component.html) buttons support style, color and size. Uploads also support icon or label display and an empty placeholder. Saved signatures preview inline for signed-in users. Anonymous portals keep the signature private.
- `documentActions` belongs to the upload field. [Download links](https://docs.appian.com/suite/help/26.12/Document_Link_Component.html) have no such setting. The Actions menu supports `EDIT_NAME` and `EDIT_DESCRIPTION` for new files uploaded to that field on this form. Manual changes override `fileNames` and `fileDescriptions` on submission. Until then only the field shows the edits. Removing a file discards its edits. Names keep their extension. Signed-in screens also offer `DOWNLOAD` and `PREVIEW` when requested. Omitting the setting retains Papillon's existing download link.
- On form submission, new uploads still in the field get their `fileDescriptions`. Names and descriptions use the original file and one-based index within each incoming batch. Signatures use singular `fileName` and `fileDescription`. Explicit `submitUploadedFiles` outside form submission and existing version targets do not receive new descriptions.
- In `a!fileUploadField`, `validations` can read `fv!files` (each file's `name`, `extension` and `size` in bytes) and `fileNames` names new uploads, from text or a list, with the upload as `fv!file`. Characters that file names can't have become underscores. `maxSelections` is checked on the server too.
- Without a target, uploads stay where they were, for a process step or `a!moveDocument` to file.
- Names of earlier versions, such as `a!gridField_25r3()`, run as the current function. An input only the old version had is reported by `papillon check`.
- `a!writeToMultipleDataStoreEntities(valuesToStore)` takes `a!entityData()` values for entities of one data store and writes all of them or none. `a!syncRecords(recordType, identifiers)` succeeds and gives back the records as `fv!recordsUpdated`. Papillon always reads records from their table, so it only works out saved custom fields again, for rows something else changed.
- `a!moveFolder`, `a!editFolderProperties` (name), `a!lockDocument` and `a!unlockDocument` work on the folders and documents a person made or may lock. The knowledge center versions do the same for top folders.
- `a!deleteDocument`, `a!deleteFolder` (set `deleteSubfolders` for one that isn't empty; on a screen every file in it must also be yours to delete), `a!createKnowledgeCenter` and `a!editDocumentProperties` (name and description) do the same for the documents and folders a person made. `a!completeTask(taskId, taskInputs)` completes a task assigned to whoever runs it, and refuses inputs the task doesn't have. `a!cancelProcess(processId)` needs an administrator, or someone with administrator rights to its process model and to those of any subprocess it waits for.
- Any input these functions don't carry out is refused by name rather than ignored. Input and `fv!` names haven't been compared with a live environment. Functions that change accounts and groups, such as `a!createGroup`, `a!addMembersToGroup` and `a!createUser`, are refused: Papillon changes those only in a step of a process model that an administrator saved, so use the step.
- The steps **Edit Group**, **Delete Group**, **Add Group Administrators** and **Remove Group Administrators** use the function names `a!editGroup`, `a!deleteGroup`, `a!addAdminsToGroup` and `a!removeGroupAdmins` as their step IDs. They run only in a process model an administrator saved. Deleting refuses built-in groups, groups that objects refer to and groups with outstanding tasks. Group administrators are kept apart from members and get no system administrator rights. Query them with `a!groupsForUser(username, true)`.
- `userdate`, `userdatetime` and `userdatevalue` use the Gregorian calendar, the only one Papillon has. The separators `keyval` and `insertkeyval` assume when none are given, and the layout of `insertquestions`, are unverified.

### My Tasks and the Task Report pattern

From eight tasks on, Home searches assigned and accepted tasks by literal text in the task or process name, or by exact task or process ID. Choose priority, Overdue and order, then Search. Pages contain up to 50 tasks. Earliest deadline puts undated tasks last. Ties use newest creation time then highest task ID. Priority, Overdue, sort order and page travel in the Home address. Back, reload and returning from a task also restore the submitted search from this tab’s session storage. A bookmark omits the search text. Signing out clears it. Changes to assignments can move tasks between pages.

A document constant can refer to the [built-in Active Tasks report](https://docs.appian.com/suite/help/26.10/api/constant-values.html) by `SYSTEM_REPORT_ACTIVE_TASKS`. No report file is expected for this identifier. Papillon uses its My Tasks columns and limits the query to the reader's assignments and groups, including for administrators. The precise column layout and visibility of the installed Appian report have not been verified.

[`runtimetypeof`](https://docs.appian.com/suite/help/26.6/fnc_informational_runtimetypeof.html) supports scalar integers, decimals, text, users, groups, dates, times, date-times and booleans. Other types return an error. The [numeric codes](https://community.appian.com/general-14/type-names-and-type-numbers-12634) come from a community listing and may differ between versions. For [time patterns](https://docs.appian.com/suite/help/24.4/fnc_text_text.html), Papillon treats uppercase H followed by MM and an AM/PM marker like lowercase h and mm. Without a marker it retains the existing 24-hour H convention. Lowercase h is always the 12-hour clock, k the 24-hour clock, and `ddd` the day with a suffix such as 21st. Use `dddd` or `EEE` for weekdays. Two-digit mm after an hour is minutes. The uppercase combination is an assumption.

In **New → Constant**, choose **Process Report → Choose → My Tasks**. In an interface, open **Patterns → Task Report**. The pattern runs immediately. To practice the constant exercise, replace `report: "My Tasks"` with `report: cons!AT_MY_TASKS_REPORT` after creating that constant. Both forms use the signed-in person's assigned and accepted tasks, including group assignments. Even administrators cannot widen this built-in report with user or group context. Model and process ID filters can narrow it.

The [Task Report Pattern](https://docs.appian.com/suite/help/26.10/task-report-pattern.html) gives field IDs and demonstration column order. The [Task Report Tutorial](https://docs.appian.com/suite/help/26.10/Task_Report_Tutorial.html) also identifies the assignee field. Papillon uses this order in the grid and in `columnConfigs` for unprojected, ungrouped My Tasks queries.

| Heading | Field | Papillon value |
|---|---|---|
| Name | c0 | Task name, with task ID in dp0 |
| Process | c3 | Process instance name, with instance ID in dp3 |
| Status | c5 | 0 assigned, 1 accepted, with instance ID in dp5 |
| Assigned To | c8 | List of users and groups. Users link to profiles. Groups display by name. |
| Received On | c2 | Creation time, newest first |

Papillon assumes the demonstration order for the built-in report. A real installation's full report definition and hidden columns have not been verified. The additional row fields c4 and c7 represent priority (0 high, 1 normal, 2 low) and deadline (possibly null). The c7 mapping is inferred. There are no synthetic c1 or c6 fields. The status selector covers only open tasks. The grid requests ten rows at a time and uses `pagingSaveInto` to change pages and sort. Changing status or sort returns to page one.

The built-in report is virtual. The literal name and the ProcessReport constant type are Papillon extensions. The Appian tutorial uses a Document constant. Existing Document references to custom process reports still work, and creating a custom report keeps its existing default columns. Verify constant XML and field mappings before exchanging packages with Appian.
