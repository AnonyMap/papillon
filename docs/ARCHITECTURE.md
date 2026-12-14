# How Papillon works

```
crates/expr      the expression language: reading, running, readable and stored forms
crates/package   ZIP packages and object XML, changed in place
crates/process   process models and the engine that advances them
crates/server    HTTP, database, records, security, command line
web/             the browser side: plain JavaScript modules, no build step
```

The first three know nothing about databases or HTTP. They call back through small traits (`Host` in `expr` and `process`), which is how tests run them alone.

## Expressions

Source becomes tokens, then a tree, and the tree is walked directly. There are two forms of the text. Stored code refers to objects by UUID (`#"_a-0000..."`), so renaming never breaks it. People see names (`rule!EQ_statusColor`). `refs.rs` converts between them.

A saved value can't be a plain value, because `saveInto: ri!cost` must remember *where* `ri!cost` lives. So each variable carries its target, and a rule's input points back to whatever the caller passed.

## A screen

1. The server evaluates the interface into a tree of components and sends it as JSON. Code never reaches the browser.
2. You type. The browser sends the component's ID and the new value.
3. The server checks that this component exists on this screen, isn't disabled, and offered this choice. Then it runs the save and evaluates everything again.
4. The browser redraws what changed.

The server never trusts the browser about what is allowed. A screen's variables are kept in PostgreSQL between steps, so the next click can go to another node.

## A process

Running processes are rows with tokens marking where they are. Advancing one takes a row lock, runs steps until everything is waiting, then commits. Each step has a savepoint, so a failing step undoes only its own work and the process stops there until someone retries it. Waiting for a time means adding a job for an engine node.

## Records

A record type maps to a table in the `appdata` schema. Queries are built with parameters, and identifiers come only from the record type's definition. Related records load one relationship at a time.

## The same design on every node

Objects are cached in memory. Every save takes a revision number, and each request asks for anything newer, so a change made on one node is seen by the next request on any other.

## In Designer

The interface designer edits text. Every component the server draws carries its position in the source, so clicking one finds its code, and changing a property replaces just that argument (`web/source.js`). Comments and layout survive.

Other editors send the server what changed, and it edits the stored XML (`crates/package/src/edit.rs`). Testing sends unsaved changes too. The server applies them, runs the object, then undoes any database change. Requests to other systems can't be undone, so only people who can edit an integration can test it.

| File in `web/` | Holds |
|---|---|
| `studio.js` | The frame around every page and editor, and shared dialogs |
| `views.js` | Applications, Explore, Build, Packages, Deploy, Monitor and application settings |
| `designer.js`, `components.js` | Interface designer, and the components and settings it offers |
| `modeler.js` | Process modeler |
| `objects.js` | Editors for every other object |
| `run.js`, `render.js` | Sites, records and tasks as people see them |
| `expr.js`, `docs.js` | Expression editor, and its help text |
