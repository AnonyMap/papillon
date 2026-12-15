# Evaluate Papillon

Run `./demo.sh`, then open http://localhost:8080. Every password is `papillon-demo`. Use a private window per person to be signed in as several at once.

For a much larger application, run `./demo.sh advanced` and follow [Building Compliance](COMPLIANCE.md).

## 1. As someone using an application (10 minutes)

1. Sign in as **ana** and open **Equipment**. Click a card to filter the list. Click a column heading to sort.
2. Choose **New request** and press **Send request** straight away. Every missing field is marked.
3. Fill it in with a cost over $500. A note appears saying it needs approval. Send it.
4. Sign in as **ben**. The request is waiting on the home page. Add a note and approve it.
5. Back as **ana**, open the request. The decision and note are there.

## 2. As a designer (30 minutes)

Sign in as **dee** and open **Designer**. It follows Appian Designer: the same views, menus and names, in Papillon's own look. Objects open in a new browser tab. **Ctrl+K** goes to any object by name.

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

**Build something small.**

1. In the list of applications, **New Application**. It makes the usual folders, and groups too if you are an administrator. Then **Build > New > Record Type**. Add fields under **Data Model** and save. The table is made for you.
2. **New > Interface**, choose **Builders > From a record type**, and pick yours.
3. **New > Expression Rule**. Add an input, and try values under **Ad Hoc Test**. **Test Cases** keeps them to run again.
4. **New > Process Model**. With a node selected, choosing another puts it after. Double-click a node for its settings. **Tools > Validate** lists mistakes. **File > Start Process for Debugging** colours each node as it finishes. It runs for real, so anything it saves or sends stays.
5. **New > Site**. Add pages and page groups, then try the navigation bar styles and branding. The preview follows. Save and **Open Site**.
6. In **Build**, select a few objects and **Add to Package**. **Missing Precedents** finds what you forgot. **Export Package** gives the ZIP to deploy.

What Designer can't do yet is in [TODO.md](TODO.md).

## 3. As the person running it (20 minutes)

Sign in as **admin** for the admin console. In a terminal, `podman` can be `docker`.

| Try | What should happen |
|---|---|
| `podman exec papillon-demo-a papillon doctor` | Checks configuration, database and cluster |
| `podman kill papillon-demo-a` while using the site | It keeps working. The admin console shows the node as down |
| `podman start papillon-demo-a` | The node rejoins by itself |
| `podman exec papillon-demo-a papillon backup /var/lib/papillon/b.tar` | One file with the whole database |
| Stop a node while ana has a form half filled in | She carries on: form state is in the database, not the node |

Deploy as a pipeline would, using the package you export from Designer:

```
podman exec papillon-demo-a papillon key add pipeline --user admin      # prints a key once
export PAPILLON_URL=http://localhost:8080 PAPILLON_API_KEY=...
cargo run -- deploy inspect ~/Downloads/equipment-requests.zip
cargo run -- deploy import  ~/Downloads/equipment-requests.zip
```

## 4. With your own Appian package

This is the test that matters most, and the one we couldn't do.

1. Export an application from Appian. `cargo run -- check package.zip` lists what is in it and what Papillon can't run. It changes nothing and needs no server.
2. Import it: as **admin**, **Designer > Import Package**. **Inspect** first.
3. Open its interfaces and processes in Designer. Anything that stops says why.

Integrations in an imported application call real systems once their passwords are set, so start with a package you know.

For the other direction, export from Papillon and **inspect** the ZIP in an Appian test environment before importing it there. Please record what Appian says: nobody has tried it yet.

## 5. Run the tests

`tests/all.sh` runs every test, then leaves browser screenshots in `target/screenshots`.

## Questions to judge it by

- Did `check` predict what stopped working in your application?
- Could you recover from a killed node, a bad import and a lost database, using only [OPERATIONS.md](OPERATIONS.md)?
- Which item in [TODO.md](TODO.md) blocks you first? That should be built next.
