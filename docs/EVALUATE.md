# Evaluate Papillon

Run `./demo.sh`, then open http://localhost:8080. Every password is `papillon-demo`. Use a private window per person to be signed in as several at once.

## 1. As someone using an application (10 minutes)

1. Sign in as **ana** and open **Equipment**. Click a card to filter the list. Click a column heading to sort.
2. Choose **New request** and press **Send request** straight away. Every missing field is marked.
3. Fill it in with a cost over $500. A note appears saying it needs approval. Send it.
4. Sign in as **ben**. The request is waiting on the home page. Add a note and approve it.
5. Back as **ana**, open the request. The decision and note are there.

## 2. As a designer (30 minutes)

Sign in as **dee** and open **Studio**. **Ctrl+K** goes to any object by name.

**Change something that exists.** Open **Equipment Requests**, then **EQ_RequestForm**.

1. Click a field and change its label on the right. The **fx** button switches a setting between a value and an expression.
2. Drag a component in from the left, or drag one already on the page. The orange name tag has a menu: duplicate, wrap in a section, move, delete. Ctrl+Z undoes.
3. **Expression** (Ctrl+M) shows the code beside the form. Ctrl+Space suggests functions, rules and fields.
4. **Test** fills in the rule inputs. **Preview** lets you use the form without sending anything.
5. Save. The gear menu has versions, which you can compare and restore, where it's used, security, and the XML an export contains.

**Build something small.**

1. **New application**, then **New > Record type**. Add a few fields and save. The table is made for you.
2. **New > Interface**, choose **From a record type**, and pick yours.
3. **New > Expression rule**. Add an input and try values on the right. **Test cases** keeps them to run again.
4. **New > Decision**. Add rows, then test them.
5. **New > Process model**. With a step selected, choosing another puts it after. Double-click a step for its settings. **Check** lists mistakes. **Start to test** colours each step as it finishes. It runs for real, so anything it saves or sends stays.
6. **New > Site**. Add your record type as a page, choose its icon, save, and open the site.

What Studio can't do yet is in [TODO.md](TODO.md).

## 3. As the person running it (20 minutes)

Sign in as **admin** for the admin console. In a terminal, `podman` can be `docker`.

| Try | What should happen |
|---|---|
| `podman exec papillon-demo-a papillon doctor` | Checks configuration, database and cluster |
| `podman kill papillon-demo-a` while using the site | It keeps working. The admin console shows the node as down |
| `podman start papillon-demo-a` | The node rejoins by itself |
| `podman exec papillon-demo-a papillon backup /var/lib/papillon/b.tar` | One file with the whole database |
| Stop a node while ana has a form half filled in | She carries on: form state is in the database, not the node |

Deploy as a pipeline would, using the package you export from Studio:

```
podman exec papillon-demo-a papillon key add pipeline --user admin      # prints a key once
export PAPILLON_URL=http://localhost:8080 PAPILLON_API_KEY=...
cargo run -- deploy inspect ~/Downloads/equipment-requests.zip
cargo run -- deploy import  ~/Downloads/equipment-requests.zip
```

## 4. With your own Appian package

This is the test that matters most, and the one we couldn't do.

1. Export an application from Appian. `cargo run -- check package.zip` lists what is in it and what Papillon can't run. It changes nothing and needs no server.
2. Import it: **Studio > Import package**. **Inspect** first.
3. Open its interfaces and processes in Studio. Anything that stops says why.

Integrations in an imported application call real systems once their passwords are set, so start with a package you know.

For the other direction, export from Papillon and **inspect** the ZIP in an Appian test environment before importing it there. Please record what Appian says: nobody has tried it yet.

## 5. Run the tests

`tests/all.sh` runs every test, then leaves browser screenshots in `target/screenshots`.

## Questions to judge it by

- Did `check` predict what stopped working in your application?
- Could you recover from a killed node, a bad import and a lost database, using only [OPERATIONS.md](OPERATIONS.md)?
- Which item in [TODO.md](TODO.md) blocks you first? That should be built next.
