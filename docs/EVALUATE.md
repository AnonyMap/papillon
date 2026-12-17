# Evaluate Papillon

Run `./demo.sh`, then open http://localhost:8080. Every password is `papillon-demo`. Use a private window per person to be signed in as several at once.

The demo landing page and [browser sample](https://anonymap.github.io/papillon/) have the same eight stops under **Try the showcases**. Start with the public portals, then try Ledger Lane as Ellis, Dispatch as Remy and Tideworks as Ira. The sample switches accounts for you and keeps AI off. On the local demo, use **Sign in** for the other applications. Running `./demo.sh` again retries portal publication if setup stopped after creating a service account.

To build your own application from scratch, try the [30-minute Field Desk tutorial](TUTORIAL.md).

For a much larger application, run `./demo.sh advanced` and follow [Building Compliance](COMPLIANCE.md).

## 1. As someone using an application (10 minutes)

1. Sign in as **ana** and open **Equipment**. Click a card to filter the list. Click a column heading to sort.
2. Choose **New request** and press **Send request** straight away. Every missing field is marked.
3. Fill it in with a cost over $500. A note appears saying it needs approval. Send it.
4. Sign in as **ben**. The request is waiting on the home page. Add a note and approve it.
5. Back as **ana**, open the request. The decision and note are there.

### Night Orchard · summer passes

Open [Night Orchard](http://localhost:8080/suite/portal/orchard) without signing in. Choose **Pair** and expand **What if it rains?** Try **Reserve my pass** with an incomplete address, then enter `sky@example.org`. The confirmation reflects the selected plan. This is a practice signup. Reload to reset it. No message goes out and there is no payment.

[![Night Orchard summer sky club, plans and signup](images/orchard.png)](http://localhost:8080/suite/portal/orchard)
[Phone view](images/orchard-390.png)

In Papillon Workbench (Designer), open **NO_Club** to see the whole page. Its cards, columns, dynamic links and form are standard components. **NO_Moonrise** holds the original illustration so the portal works without an image host.

### Tideworks · harbor operations

Sign in as **ira** at [Tideworks](http://localhost:8080/suite/sites/tide). The morning watch covers nine vessels carrying 433 containers. Select **Unloading** under Arrival register. Two vessels remain. Open **Copper Lark** to see who handles its 84 containers of ceramic tiles.

[![Tideworks morning watch with area, column and pie charts](images/tide.png)](http://localhost:8080/suite/sites/tide)
[Phone view](images/tide-390.png)

**TW_Watch** reads up to 100 arrivals for its totals and berth and status charts. Crane moves are a fixed hourly comparison. Filtering changes only the register. The vessel link opens the **TW_Manifest** record view.

### Ledger Lane · check an invoice

Sign in as **ellis** at [Ledger Lane](http://localhost:8080/suite/sites/ledger). Upload the [Juniper Paper image](../examples/invoices/JP-042.png) or [Lake Street PDF](../examples/invoices/LB-207.pdf). Use only fictional files. **Suggest fields** sends the upload to the configured [AI service](AI.md) when enabled. OpenAI-compatible providers need the image. With AI off, the form explains how to continue manually.

Check the supplier, invoice number and total against the original. The test service below misplaced the decimal point. Correct **645.00** to **64.50** for JP-042. The PDF total is **112.75** for LB-207. **Submit invoice** files the document and reviewed values in a completed LL File invoice process. Check the name in Workbench monitoring as admin. No payment is made.

![Manual entry with AI off](images/invoice-manual.png)
![A deliberately incorrect test suggestion before review](images/invoice-review.png)

### Dispatch · one app, three sites

Sign in as **remy**. In each site, select **View 03**. The same route moves from Orchard House to Cedar Market at 14:15. Reload to return to stop 02. The selection stays on your screen.

[County Service](http://localhost:8080/suite/sites/county) uses a register with one row per stop and a centered navigation bar.

![County Service delivery register](images/county.png)

[Sunny Parcel](http://localhost:8080/suite/sites/sunny) uses rounded cards and a pink header with a highlighted tab.

![Sunny Parcel tracking cards](images/sunny.png)

[Vector Ops](http://localhost:8080/suite/sites/vector) has a sidebar and a dark work area. On a phone the sidebar moves above the route.

![Vector Ops route console](images/vector.png)

In Workbench open **Dispatch**. Site settings control the navigation, background and accent. Each page passes an edition number to **DS_Tracker**, which sets the layout, labels and colors inside the page. Rebuild with `python3 tools/build_dispatch.py` in an empty Workbench using the same credentials as Common Ground. Ledger Lane uses `tools/build_intake.py`.

### Pressroom · print shop board

Open the [day board](http://localhost:8080/suite/portal/press) without signing in. Choose **Print 01** on Night market, then **Finish 01**. The job moves from Queued through Printing to Ready, bringing the pickup count to three. **Back 01** returns it to Printing. On a phone, scroll down for the next lane. Each visitor has a separate practice board. Reload to reset all six jobs.

[![Pressroom with two print jobs in each lane](images/pressroom.png)](http://localhost:8080/suite/portal/press)
[Phone view](images/pressroom-phone.png)

### Northline · service status

Open the [rail bulletin](http://localhost:8080/suite/portal/rail) without signing in. Choose **Alerts only**, open **Bay Loop** for a detour and switch to **East Ridge**. **All lines** restores the six routes. The morning snapshot uses fictional NL Line records.

[![Northline service board](images/rail.png)](http://localhost:8080/suite/portal/rail)
[Phone view with travel advice](images/rail-phone.png)

### Common Ground · neighborhood grants

[![The public grant portal](images/fund.png)](http://localhost:8080/suite/portal/fund)

1. Open [Common Ground Fund](http://localhost:8080/suite/portal/fund) without signing in and choose **Start a proposal**. Use fictional details. Choose Canal and watch the neighborhood total and current month change on Val’s dashboard. Ask for $600 of materials and $200 of labor for a community garden.
2. Sign in as **jo** and open **Community impact** from Home. Check both budget lines and give four points. As **lou**, give **Value for money** three points. The two tasks run in parallel with a two-day deadline and a reminder to trustees after 36 hours (outbound mail needs configuration).
3. As **val**, open **Trustee decision** from Home. Choose **Award grant**. Open [Common Ground](http://localhost:8080/suite/sites/grants), choose **Proposals**, then the project. Choose **Issue award letter**, **Start**, and reopen the record to download the $800 PDF. A signed-in trustee issues it because public process documents belong to the visitor session.
4. Try **New proposal** on the list for an application received on paper. Give either criterion two points. Once both scores arrive, the decision table declines it without sending a trustee task. Compare the charts on **Portfolio**.

[![The trustee dashboard with award totals and the budget mix](images/grants.png)](http://localhost:8080/suite/sites/grants)

The ZIP imports with the portal closed. The local demo creates a dedicated basic account and publishes the form with the host’s Python 3. Keep the demo on localhost.

### Optional AI suggestions

AI starts off. Jo and Lou can still score proposals, and Nate can still read [case notes and documents](CASES.md#case-briefing). The browser sample runs locally and cannot call a provider.

To try both integrations with a disposable model, export the [provider settings](AI.md) in your shell and start `DEMO_AI=1 ./demo.sh`. Both nodes receive only the exported `PAPILLON_AI_PROVIDER`, `PAPILLON_AI_MODEL`, `PAPILLON_AI_URL`, `PAPILLON_AI_REGION` and `PAPILLON_AI_API_KEY` settings. Use an address reachable from the containers. Container operators can inspect environment variables. Use fictional files and a test key. Restart without `DEMO_AI=1` to turn AI off.

For an existing demo, use a fresh name and port, for example `DEMO_NAME=papillon-tour PORT=8091 DEMO_AI=1 ./demo.sh`. Existing installations keep their imported application versions and edits. Use the new port in the links above.

1. As **val**, choose **Proposals → New proposal**. Attach a supporting document and an estimate. Try two short text files. Public intake remains text only.
2. As **jo**, open **Community impact** and choose **Draft summary and risks**. The GF_ReviewDraft integration sends the proposal details, requested total, review question and both files to the configured service. Check the draft against the originals.
3. Edit the suggestion and choose **Use suggestion** to append it to your own notes, or **Discard** it. Only **Send score** submits the reviewer notes. An unaccepted draft stays out of the process and proposal. After both reviewers submit, trustees see the submitted notes. Scores and funding decisions stay with people.

## 2. As a designer (30 minutes)

Sign in as **dee** and open **Workbench**. It follows Appian Designer: similar views and menus with Papillon’s own [product names](TERMS.md). Objects open in a new browser tab. **Ctrl+K** goes to any object by name.

**Look around.** Open **Equipment Requests**.

1. **Explore** shows what the application is made of. The button at the right of a card shows what it uses and what uses it.
2. **Build** lists every object. Select one to see what you can do with it. The buttons at the right switch between a flat list and folders.
3. **Monitor** shows design guidance, processes and tables. The gear has the application's security summary and test cases.

**Change something that exists.** In **Build**, open **EQ_RequestForm**.

1. Click a field and change its label under **Component Configuration**. The **fx** button switches a setting between a value and an expression.
2. Drag a component in from the palette, or drag one already on the page. The orange name tag has a menu. Ctrl+Z undoes.
3. The two buttons beside the name switch between design and expression mode (Ctrl+M). Ctrl+Space suggests functions, rules and fields.
4. **Test** fills in the rule inputs. **Preview** lets you use the form without sending anything. The buttons after it preview a site's branding and a phone.
5. Save. The gear has versions, which you can compare and restore, dependents, security, and the XML an export contains.

**Try the visual editor.** Create an interface from **Two-column form**. On the first text field, choose **Data**, then **Use a variable** beside **Value**. Create a rule input called `reviewer`. Workbench binds both **Value** and **Save Into**. Turn on **Preview**, type a name and tab out to see the input change. Turn off Preview to edit again.

Drag **Read-only grid** to the bottom edge of the columns. Look for a line across both columns. Choose **EQ Request**, clear the initial selection and search for **Title**, **Quantity**, **Estimated cost** and **Status**. Selections survive a new search. Choose **Add grid**, save and reopen. Preview entries are temporary.

![Two-column assessment with a full-width equipment grid in Preview](images/review-preview.png)

**Build something small.**

1. In the list of applications, **New Application**. It makes the usual folders, and groups too if you are an administrator. Then **Build > New > Record Type**. Add fields under **Data Model** and save. The table is made for you.
2. **New > Interface**, choose **Builders > From a record type**, and pick yours.
3. **New > Expression Rule**. Add an input, and try values under **Ad Hoc Test**. **Test Cases** keeps them to run again.
4. **New > Process Model**. With a node selected, choosing another puts it after. Double-click a node for its settings. **Tools > Validate** lists mistakes. **File > Start Process for Debugging** colours each node as it finishes. It runs for real, so anything it saves or sends stays.
5. **New > Site**. Add pages and page groups, then try the navigation bar styles and branding. The preview follows. Save and **Open Site**.
6. In **Build**, select a few objects and **Add to Package**. **Missing Precedents** finds what you forgot. **Export Package** gives the ZIP to deploy.

What Workbench can't do yet is in [TODO.md](TODO.md).

## 3. As the person running it (20 minutes)

Sign in as **admin** for the admin console. In a terminal, `podman` can be `docker`.

| Try | What should happen |
|---|---|
| `podman exec papillon-demo-a papillon doctor` | Checks configuration, database and cluster |
| `podman kill papillon-demo-a` while using the site | It keeps working. The admin console shows the node as down |
| `podman start papillon-demo-a` | The node rejoins by itself |
| `podman exec papillon-demo-a papillon backup /var/lib/papillon/b.tar` | One file with the whole database |
| Stop a node while ana has a form half filled in | She carries on: form state is in the database, not the node |

Deploy as a pipeline would, using the package you export from Workbench:

```
podman exec papillon-demo-a papillon key add pipeline --user admin      # prints a key once
export PAPILLON_URL=http://localhost:8080 PAPILLON_API_KEY=...
cargo run -- deploy inspect ~/Downloads/equipment-requests.zip
cargo run -- deploy import  ~/Downloads/equipment-requests.zip
```

## 4. With your own Appian package

This is the test that matters most, and the one we couldn't do.

1. Export an application from Appian. `cargo run -- check package.zip` lists what is in it and what Papillon can't run. It changes nothing and needs no server.
2. Import it: as **admin**, **Workbench > Import Package**. **Inspect** first.
3. Open its interfaces and processes in Workbench. Anything that stops says why.

Integrations in an imported application call real systems once their passwords are set, so start with a package you know.

For the other direction, export from Papillon and **inspect** the ZIP in an Appian test environment before importing it there. Please record what Appian says: nobody has tried it yet.

## 5. Run the tests

`tests/all.sh` runs every test, then leaves browser screenshots in `target/screenshots`.

## Questions to judge it by

- Did `check` predict what stopped working in your application?
- Could you recover from a killed node, a bad import and a lost database, using only [OPERATIONS.md](OPERATIONS.md)?
- Which item in [TODO.md](TODO.md) blocks you first? That should be built next.
