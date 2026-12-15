# To do

Things we understand but haven't built. Anything on this list that a package uses is reported by `papillon check`, refused, or stopped with a message. Nothing is silently ignored, except where marked **quiet**.

Order within a section is roughly by value.

## First

- [ ] **Try an export in a real Appian environment**, and correct whatever it rejects
- [ ] Compare expression results with a real environment, starting with the assumptions in COMPATIBILITY.md
- [ ] Record-level security rules. Until then those records are for administrators only
- [ ] Time zones. All times are GMT (**quiet**)

## Operations

- [ ] TLS to PostgreSQL
- [ ] SAML single sign-on. OpenID Connect and LDAP work
- [ ] Two-step verification for Papillon's own passwords. People who sign in through a provider get whatever it asks for
- [ ] Warning people five minutes before an idle session ends, as Appian does
- [ ] A trusted certificate authority for LDAP and OpenID providers with private certificates
- [ ] Database scripts, plug-ins and admin console settings in deployments
- [ ] Comparing two environments, and deploying straight from one to another
- [ ] Run on a production Kubernetes cluster with a real ingress (tested on a local kind cluster so far), then a Helm chart or operator
- [ ] Documents in object storage instead of the database
- [ ] Group membership rules, filled from people's profile fields
- [ ] Automatic clean-up of finished processes, old screens and old versions
- [ ] Changing settings from the admin console
- [ ] Load testing. Nobody has measured how many people a node can serve
- [ ] Tracing, and a ready-made Grafana dashboard

## Data

- [ ] Calculated record fields
- [ ] Record types backed by an expression, a service or another system
- [ ] Other databases as data sources (MySQL, Oracle, SQL Server)
- [ ] Filtering on fields nested inside a data type in `a!queryEntity`
- [ ] Stored procedures
- [ ] Record events and change history
- [ ] Document versions. A new upload replaces the file

## Expressions

- [ ] `a!queryProcessAnalytics` and process reports
- [ ] `rf!`, used by older record filters
- [ ] Less common functions. `papillon check` names the ones your package needs
- [ ] More plug-in functions built in, such as the Excel readers many applications use. Until then an administrator can give any plug-in a stand-in (see COMPATIBILITY.md)

## Processes

- [ ] Starting a process when an email arrives
- [ ] A business calendar: working days, hours and holidays, and the `cal…` functions that use it
- [ ] The remaining smart services: removing group members, editing users, PDF and Word generation, and more. Plug-in steps can have a stand-in
- [ ] Parent groups (Create Group refuses Parent_Group)
- [ ] Join settings on OR gateways, and on steps with several incoming flows
- [ ] Choosing whom each step runs as. Steps run with the rights of whoever moves the process on, and after a timer, of the person who started it
- [ ] Message events, rule events, escalations, deadlines
- [ ] Emailing people when they get a task
- [ ] Moving running processes to a newer version of their model. They finish on the version they started with
- [ ] Swim lanes are kept but not drawn
- [ ] Editing exception flows in the modeler. Existing ones run

## Interfaces

- [ ] Validation groups, and checking each wizard step before the next
- [ ] Components that show a placeholder: organisation chart, hierarchy browser and scatter charts
- [ ] Verify translation set XML and stored references against a populated Appian export
- [ ] Offline use and native mobile apps

## Designer

- [ ] Data type versions: Appian keeps older versions of a changed data type for processes already running; Papillon changes it in place
- [ ] User filters: default choices, date ranges, and choosing which filters a grid shows in Designer
- [ ] A query editor, so queries needn't be written as expressions
- [ ] Integration bodies in several parts, and sign-in with OAuth
- [ ] More design guidance: slow expressions, and unused inputs and variables. Today it covers missing objects, security, tests, descriptions and unused objects
- [ ] Record-level security, calculated fields and record events have no editor, because they don't run yet
- [ ] Response times and performance charts under Monitor
- [ ] Appian's plug-ins view. It is greyed out under New
- [ ] Portals: Appian's own export format (none was available to follow), reCAPTCHA, and file uploads for visitors
- [ ] News: record tags, @mentions, and posts by people rather than processes
- [ ] A draft of a process model beside its published version. Today saving publishes
- [ ] Expressions for a site's name, and the remaining site settings
- [ ] Importing a table's structure from an existing database
- [ ] Two people editing at once: merging their changes. Today each sees the other, a newer version is announced at once, and a save over it is refused

## Case management

- [ ] Finish the [case management application](CASES.md): case records and intake, a workspace for case workers, a control panel for case managers, reusable task blocks, service levels, routing, and cases from email. Built from ordinary Papillon objects

## Probably never

Robotic process automation, process mining and AI skills are separate products in their own right. Their objects are kept in packages but don't run.
