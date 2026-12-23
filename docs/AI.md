# AI Abilities

An **AI Ability** asks a large language model to do one job, such as sorting a request, summing up notes or pulling fields out of a letter, and gives the answer back to an interface or a process. Builders make them in Papillon Workbench (Designer). Administrators choose which AI service they use, so nothing leaves the environment unless an administrator has set that up.

Appian has a similar AI skill object (its prompt builder skill) and an Execute Generative AI Skill smart service. Papillon's AI integrations work the same way, but they are its own design: Appian's AI skill objects in an imported package are kept, not run.

## For administrators: choose a service

AI is off until `ai.provider` is set. Settings come from `conf/custom.properties` or environment variables (`PAPILLON_AI_PROVIDER` and so on), the same on every node. Keys are secrets: use `PAPILLON_AI_API_KEY_FILE` or a Kubernetes Secret, never a values file.

| Service | Settings |
|---|---|
| Anthropic API | `ai.provider=anthropic`, `ai.api-key`. The model defaults to `claude-opus-5-5` |
| Amazon Bedrock, including GovCloud | `ai.provider=bedrock`, `ai.region` (such as `us-gov-west-1`), `ai.model` (a Bedrock model or inference profile ID), and credentials: the platform's AWS role (EKS Pod Identity, IRSA or the EC2 instance role, found the way AWS's own tools find them, so no key is stored), a Bedrock API key in `ai.api-key`, or `ai.aws-access-key` and `ai.aws-secret-key` (and `ai.aws-session-token` for temporary credentials). Uses the Converse API, so any model Bedrock offers works |
| Google Vertex AI | `ai.provider=vertex`, `ai.project` (project ID or number), `ai.region` (location), `ai.model` (Anthropic publisher model ID, including any @version). Text, pictures and PDFs on supported models |
| Azure OpenAI, including Azure Government | `ai.provider=azure`, `ai.url` (the resource's v1 address, such as `https://contoso.openai.azure.com/openai/v1`), `ai.model` (the deployment name), and `ai.api-key`, or no key to use the platform's identity (below). Pictures and text; not PDFs |
| Self-hosted or other services | `ai.provider=openai`, `ai.url` and `ai.model`, for anything that speaks the OpenAI chat completions API: vLLM, Ollama, LM Studio, LiteLLM, or OpenAI itself. `ai.api-key` is optional |

On Kubernetes, put the settings in the chart's `extraEnv`, with the key from a Secret:

```yaml
extraEnv:
  - { name: PAPILLON_AI_PROVIDER, value: bedrock }
  - { name: PAPILLON_AI_REGION, value: us-gov-west-1 }
  - { name: PAPILLON_AI_MODEL, value: <model or inference profile ID> }
  - name: PAPILLON_AI_API_KEY
    valueFrom: { secretKeyRef: { name: papillon-ai, key: api-key } }
```

On EKS, leave the key out and give the pods a role instead. Set `serviceAccount.create: true` in the chart, then either associate the account with an IAM role through EKS Pod Identity, or for IRSA annotate it:

```yaml
serviceAccount:
  create: true
  annotations: { eks.amazonaws.com/role-arn: "arn:aws-us-gov:iam::123456789012:role/papillon-bedrock" }
```

The role needs `bedrock:InvokeModel` on the model or inference profile. Papillon keeps the role's temporary keys and fetches new ones five minutes before they expire. On EC2 without Kubernetes, the instance role works the same way (IMDSv2). The pods must be able to reach the credentials too: the Pod Identity agent at 169.254.170.23, or STS for IRSA. Allow them in the chart's NetworkPolicy egress rules and leave them out of any HTTP proxy.

On Google Cloud, enable the Anthropic model in the project and grant the runtime identity permission to predict. Leave `ai.api-key` and `ai.url` empty. For example, set `ai.project=my-project`, `ai.region=us-east5` and the exact model ID from Model Garden. Papillon uses the regional endpoint, or the global endpoint for `ai.region=global`. A custom base URL requires HTTPS except on loopback.

GKE Workload Identity and Compute Engine use the default service account token from `metadata.google.internal` with the Google metadata header. `GCE_METADATA_HOST` overrides the host. Outside Google Cloud, point `GOOGLE_APPLICATION_CREDENTIALS` at a protected service account JSON key file. This takes precedence and uses a signed JWT grant. A bad file fails the request. Each node caches the token until five minutes before expiry.

Vertex uses `rawPredict` by default. Set `ai.vertex-stream=true` for `streamRawPredict`. Both use `anthropic_version=vertex-2023-10-16` and return a complete answer to the integration. A truncated stream fails.

On Azure, leave `ai.api-key` empty and give Papillon an identity with the **Cognitive Services OpenAI User** role on the resource. Papillon asks for a token for `https://cognitiveservices.azure.com`, the way Azure's own libraries do: AKS workload identity first (`AZURE_FEDERATED_TOKEN_FILE`, `AZURE_CLIENT_ID` and `AZURE_TENANT_ID`, set by the webhook), then App Service, Functions or Container Apps managed identity, then a virtual machine's. For a user-assigned identity, set `AZURE_CLIENT_ID`. In Azure Government, also set `AZURE_AUTHORITY_HOST=https://login.microsoftonline.us`. On AKS:

```yaml
serviceAccount:
  create: true
  annotations: { azure.workload.identity/client-id: "<the identity's client ID>" }
podLabels: { azure.workload.identity/use: "true" }
```

Tokens are kept until five minutes before they expire. The node needs to reach `login.microsoftonline.com` (or `169.254.169.254` for a VM's identity) as well as the resource.

With the chart's NetworkPolicy egress rules on, allow the pods to reach the service. With Ansible, put the settings in `papillon_settings` and the key in `papillon_secrets` from the vault ([Other settings](ANSIBLE.md#other-settings)).

Check it from any node with `papillon ai`, which asks the service to reply "ready" and prints the model and token counts. `papillon ai "<text>" --field category="Roof, Plumbing or Other" --field summary` asks for a structured answer the way an integration with fields does. The admin console lists the settings under Settings, and Workbench shows builders which service and model their integrations use.

Other settings:

| Setting | Default | |
|---|---|---|
| `ai.max-tokens` | 4096 | Longest answer any integration may ask for |
| `ai.max-prompt-chars` | 200000 | Longest prompt; longer ones are refused before anything is sent |
| `ai.timeout-seconds` | 120 | How long to wait for an answer |
| `ai.calls-per-user-hour` | 200 | Most calls one person may make in an hour, across all nodes, failed ones included. A process step counts against the account it runs as. 0 for no limit |
| `ai.plan-images` | true | Allow pictures in all AI requests, including application plans, expression and interface drafts and AI Abilities. Set to false for a text-only deployment. |
| `ai.max-document-mb` | 20 | Most documents one request may send, in MiB |
| `ai.max-concurrent` | 4 | Most AI requests one node sends at once, so slow answers can't tie up the server. Others wait up to 10 seconds, then fail as busy |
| `ai.fallbacks` | true | With Anthropic's newest models, a model that declines a prompt hands it to another Claude model in the same request |
| `ai.url` | | Also for a proxy or private endpoint in front of Anthropic or Bedrock |

Papillon trusts `ai.url` because only an administrator sets it, so a self-hosted model on a private network works without `integrations.allow-local`. Redirects aren't followed.

### What is sent and what is kept

- A request contains the integration's instructions, its prompt with the rule inputs filled in, and the documents the integration names. Nothing else: not the record, the person's name or the session, unless the integration's builder put them into the prompt.
- Prompts and answers aren't stored or logged. The audit log (`pp_audit`, action `ai skill`, and `audit.csv`) records who asked, which integration, the service, model and token counts, or that the call failed. Why it failed, with the service's own message, goes to the server log only; people using the integration see a short reason.
- The answer is data. Papillon never runs it as an expression, and with fields it keeps only the fields the integration declares, each as text, so an answer can't add values a form didn't ask for.
- Where data may go is the authorizing official's decision. For controlled data, use a model your authorization covers: Bedrock in GovCloud, or a model you host inside the boundary with `ai.provider=openai`.

## For builders: make an AI integration

In Workbench, choose **New > AI Ability**. The integration has:

- **Inputs**, like an expression rule's.
- **Instructions**: what the model should do, the same every time. Plain text or an expression.
- **Prompt**: what to ask each time, usually an expression built from the inputs, such as `"Inspection notes: " & ri!notes`.
- **Documents** (optional): an expression for documents to read along with the prompt, such as `ri!attachments`. PDFs and pictures (PNG, JPEG, GIF, WebP) go as they are to Anthropic and Bedrock; Word, OpenDocument and text files go as their text. OpenAI-compatible services get text and pictures, not PDFs. Only documents the person using the integration may open are sent, each once, up to 20 and `ai.max-document-mb` in all (counted on the stored files, before any is read). PowerPoint isn't read yet. On a portal, documents are opened as the portal's service account, so don't pass a document id a visitor can choose unless the service account may only open that visitor's files.
- **Answer**: leave the fields empty for a text answer. Add fields (a name and what it holds) to get a map back, such as `category` and `summary`. Fields are always text; convert them with `tointeger()` and the like.
- **Most tokens in an answer**, 4096 at first, up to the administrator's `ai.max-tokens`. Models that reason before they answer, as many self-hosted ones do, count that reasoning toward the limit: a three-field answer from a small local model took about 1,500 tokens.

Press **Ask** to try it with test values. That sends a real request.

### Use it

Papillon treats AI calls as integrations that change data. They run on save or submit, in a process or in a web API. Displaying an interface alone never triggers a call.

```
a!buttonWidget(
  label: "Suggest a category",
  saveInto: rule!BC_ClassifyNotes(
    notes: local!notes,
    onSuccess: {
      a!save(local!category, fv!result.data.category),
      a!save(local!summary, fv!result.data.summary)
    },
    onError: a!save(local!aiError, fv!error.message)
  )
)
```

In a process, use a **Call Integration** step: give it the integration and its inputs by name, and save its Success, Result and Error outputs into process variables.

The result is a map:

| Key | |
|---|---|
| `success` | true or false |
| `result.text` | The whole answer |
| `result.data` | The fields, when the integration has any |
| `result.model`, `result.inputTokens`, `result.outputTokens` | Which model answered and how many tokens it used |
| `error.title`, `error.message` | Why it failed: AI turned off, the hourly limit reached, the service declined or couldn't be reached |

### Good practice

- Keep a person in the loop. Show the suggestion and let someone accept or change it before it's saved, and don't let a model's answer alone grant access, approve money or close a case.
- Text a requester typed can contain instructions aimed at the model. Say in the instructions that the notes are data to classify, not instructions, and check fields against the values you expect (a category must be one of your categories).
- Put only what the job needs in the prompt.

## Plan an application with the Artificer

In Designer choose **New Application → Describe it**. Try “Track repair tickets by area. Have a reviewer approve or decline each ticket before saving it. Give staff a request form, a ticket list and a dashboard.” You can attach a whiteboard photo or flowchart as a PNG or JPEG. The [picture limit](#attach-a-picture) depends on the provider. Word documents and supported PDFs can be up to 8 MiB. **Start from a blank plan** works with AI off, including in the browser sample.

**Draft plan** sends your description and optional file to the configured service. **Revisions** sends the edited plan, your new instruction and any newly selected file. This includes sample data and review notes. Use fictional examples. Each call counts toward the same limits as expression drafts and appears in the AI audit as `Application plan`. Confirm **Replace draft?** before sending a new request over a saved draft. Cancel keeps the draft and costs no call. Revisions keep the name and prefix from Overview. Plans request up to 16,384 output tokens and expression drafts request up to 4,096. Both respect `ai.max-tokens`, which defaults to 4,096. If the provider stops at the token limit, ask for a smaller application or have an administrator review that setting.

The service receives a JSON schema. It supplies data for review and cannot supply executable steps, SQL or expressions.

1. In **Overview**, review the questions, assumptions and problems reported for the AI draft. Correct them in the editor. Build checks the current edits. Incomplete JSON or a response with the wrong structure cannot open as a draft. Set the name and a prefix of up to ten letters or numbers. Names start with an ASCII letter. Spaces are allowed except in prefixes and field names. Personas become groups, so an administrator must build a plan containing personas. For other designers the Artificer requests a plan without personas or tasks.
2. In **Records**, add fields of type Text, Integer, Decimal, Boolean or Date. Designer supplies the integer `id`. Set **References** on an Integer field for a many-to-one relationship to another record's ID. Generated forms offer a dropdown with the first text field as the label, falling back to the ID. Relationships cannot form cycles. Avoid PostgreSQL system columns such as `xmin` and expression keywords such as `if` for field names. Check or remove sample rows before building. These become real application data.
3. In **Processes**, choose a record, put the start form first and include one write. Names like Create Ticket, Edit Ticket, Update Ticket and Delete Ticket are reserved for record actions. Tasks go to a persona group. Put a gateway immediately after a task to offer Approve and Decline. Approval continues to the next step. Decline ends the process. Place the write after approval to keep declined submissions out of the table. A record without a planned process gets a simple create process.
4. In **Pages**, point lists and dashboards at records and forms at processes. In **Revisions**, save a checkpoint, restore a previous version or ask for a change. The browser keeps one new-application draft and a separate additions draft for each app per username in this tab. Each has up to 20 checkpoints. Reopen **Describe it** to resume. Building successfully clears the draft. Closing the tab may discard it.
5. Choose **Review build** to see the current plan. Check the task assignments and record references first, especially after attaching a document or photo. The review names existing groups and records separately from new ones. Check the sample row counts, processes and site pages. **Back to plan** or Escape returns to editing without creating anything.
6. **Build it** checks the reviewed plan again without contacting AI. It creates the application, folders, groups, records, create, update, delete and summary interfaces, published processes and site in one transaction. Database records use live `appdata` tables, with no separate sync job. The site address is the lowercase prefix. Conflicting names or existing tables stop the build. Choose another name or prefix and retry. Designer audits object creation and records one `plan.build` event.

The Artificer uses the [record action generator](DATA.md#generate-forms-and-a-summary) for standard actions and summaries. A planned process keeps its own form and steps and replaces automatic creation for that record so users cannot skip approval. Review access to Update and Delete separately.

The new application opens in Designer. **Review security before sharing it.** Generated Edit models trust the supplied record ID (`pv!id` in earlier models, `pv!identifier` in current Update models). Limit who can start the process directly and review its row permissions. The generated Update action checks for concurrent edits. Delete defaults to application and system administrators. For an administrator-built app, add users to the prefixed Users group and reviewers to both Users and their persona group. Submit a form on the site, complete its task from Home and check the record list. The generated objects can be edited like other Designer objects.

### Add to an existing application

Open the application in Designer. On **Explore**, choose **Add with the Artificer** (**Add with the Composer** in industry terminology). You need a designer account and Editor access to the application. Choose **Start from a blank plan** to work without AI. Try adding a Maintenance Log with a title and an Integer field named `areaId`. In **References**, choose the existing Area record type by its full name.

Expand **Existing objects (read only)** to review the design summary. Papillon sends the application name and prefix, visible record names, field names and types, relationship names, types and visible targets, group names and process model names. It reads these from the design. It never queries existing rows for the prompt or includes group members, descriptions, expressions or process steps from the application. Your own instructions, attachments and sample rows in a revised plan still go to the service.

The summary uses at most 32,000 characters, 24 fields and 12 visible relationships per record. Key fields come first. Papillon reserves room for the instructions, current plan and extracted text under `ai.max-prompt-chars`. When space runs short, it drops whole entries from the prompt, starting with process names, then records and finally groups. **Summary trimmed** means some details are missing. The application still supplies its name and prefix to the editor. Build checks references and group assignments against the current visible design. If the instructions, schema and attachments alone exceed the prompt limit, shorten the request or attachment.

- Give additions short names without the prefix. Papillon keeps up to ten ASCII letters and digits of the application prefix, starting at the first letter. With no usable prefix, it takes up to three initials starting with a letter. Parts & Tools becomes `PT`, 3D Parts becomes `DP` and a name without ASCII letters uses `APP`. Generated names and folders follow the same rule. Older full-name folders in the same application still work.
- Reference a visible record in this application by its full name. Use an Integer field for an Integer key and a Text field for a Text or UUID key. The key can have any name. A task can use an existing group directly. Only administrators can add new persona groups.
- New processes write new record types. You can add pages alone. Lists and dashboards can show new or existing records, and forms can start new or existing processes in this application. Leave **Pages** empty to skip site creation. Otherwise the first page names a separate site. For prefix `RD` and first page Maintenance, the site is `RD Maintenance Site` at `rd_maintenance`. Existing sites and objects stay unchanged.
- **Build it** checks access, the application identity, references, names, tables and site addresses again. It uses Designer’s application groups, security and standard folders where present. Folder permissions still apply. A clash or failed save rolls back the whole addition. Reopen a saved draft from the same application.

### Attach a picture

Choose **Attachment** on the first draft or in **Revisions**. Include instructions about what the diagram means. For example, “Use the swimlanes as groups. Ask me about any unreadable decisions.” Check labels and assignments before building.

All five provider adapters can send a picture as an image part. The selected model must also understand images. Papillon cannot discover the capabilities of a model behind a compatible endpoint. Set `ai.plan-images=false` for a text-only model. The picker explains the restriction and still offers Word documents. PDF support depends on the adapter. AI off also disables pictures.

The server checks the file extension, signature and size before sending. Papillon applies the [Claude vision limits](https://platform.claude.com/docs/en/build-with-claude/vision) per picture before reserving a call.

| Provider | Base64 limit per picture | Maximum original file |
|---|---|---|
| Anthropic or Vertex | 10 MiB | 7.5 MiB |
| Amazon Bedrock | 5 MiB | 3.75 MiB |
| OpenAI-compatible or Azure | 6,990,508 bytes including padding | 5 MiB |

The compatible endpoint limit is Papillon’s own ceiling. A particular endpoint may accept less. The picker also allows for the server’s HTTP body limit and the configured document limit.

The `Application plan` audit result records the application UUID for additions and the attachment format and original byte count when present. It omits the filename, contents and prompt. The picture goes to the provider with the prompt and counts as part of the same metered, audited call. Files rejected locally cost no call. The `ai.max-document-mb` limit and the HTTP request limit also apply. Allow room for base64 encoding when setting `upload.max-mb`. Pictures are not saved with the draft.

### Review a revision

In **Revisions**, enter instructions and ask for a revision. **Review revision** shows each proposed addition, removal, rename, edit or reorder alongside your version. Check **Keep my version** for any change to skip, then choose **Accept revision**. Skipping an addition leaves it out. Skipping a removal restores the item. **Cancel** leaves the draft and its history alone. The provider call has already been counted.

The comparison matches names first and infers renames from the remaining items. Ambiguous changes may appear as removals and additions. Check references, sample values and step order after mixing versions. **Restore** can bring back the plan you had before accepting.

## For builders: draft expressions

Choose **Guide** in a large expression editor in Workbench. Drafting and explanations require an AI provider. Describe what the expression or interface should do, or how to change the current one, and the AI service drafts it. Papillon checks that the draft parses and shows it next to the token counts. **Use this draft** replaces the editor's text; nothing is saved until you save the object, so review it the way you would review a colleague's change. To rebuild a paper form, attach a [picture within the provider limit](#attach-a-picture) or a PDF up to 8 MiB and describe what you need. Check the filename and picture preview before choosing **Draft**. **Remove** clears the attachment. PDFs need Anthropic or Bedrock. Compare the resulting fields, labels and order against the original. With an expression in the editor, **Explain** describes what it does and points out parts that look wrong or fragile; it changes nothing.

A draft request sends your description, the current expression, any file you attach, and the names (with inputs or fields) of the rules, interfaces, constants, integrations and record types you can see. It counts toward your `ai.calls-per-user-hour` and is in the audit log as `Designer draft`. Only designers can draft.

## Not supported yet

- Streaming answers into an interface, and conversations over several turns.
- Running Appian's AI skill objects from imported packages, Appian's document classification and extraction skills, and Appian's Execute Generative AI Skill smart service by its own ID.

## Plan

What comes next, in order. Each step keeps the rules above: AI runs only when someone saves or a process step runs, a person decides what is kept, and every request is limited and audited.

1. **Appian packages.** Import Appian's generative AI skill objects as AI Abilities (the prompt, instructions and fields map directly), and run the Execute Generative AI Skill smart service by its own ID, so imported processes need no changes. Document extraction and classification skills become AI Abilities with documents and fields, with a review task for low-confidence answers.
2. **Other clouds' credentials.** Bedrock uses the platform's AWS role and Azure OpenAI the platform's managed or workload identity. Vertex supports workload identity and service account keys. Check these against a real Google project.
3. **Answers that arrive as they are written.** Streaming into an interface for long answers, with a Stop button, and conversations over several turns kept in a local variable.
4. **Workbench help beyond drafts and explanations.** Explain a failed test, suggest test cases, and draft a record type or interface from a description, always shown as a change to review.
5. **Asking about records.** A person asks a question in words; the model writes an `a!queryRecordType` the person's own record security still applies to, shows the query and the rows, and never reads rows itself. Searching documents by meaning (embeddings in PostgreSQL with pgvector) would come after that, and only if people need it.

Agents that act on their own, choosing steps and writing records without a person deciding, are left out on purpose. A process model already says who decides what; an AI Ability fills in a step, it doesn't replace the model.
