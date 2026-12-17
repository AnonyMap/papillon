//! Record action and summary templates shared by Designer and the application planner.
use super::*;

fn items(v: &J) -> &[J] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn s(v: &J) -> &str {
    v.as_str().unwrap_or_default()
}
fn quote(t: &str) -> String {
    format!("\"{}\"", t.replace('"', "\"\""))
}
fn label(f: &J) -> String {
    quote(if s(&f["label"]).is_empty() { s(&f["name"]) } else { s(&f["label"]) })
}
pub(super) fn field(o: &Obj, f: &J) -> String {
    format!("#\"{}{}/{}\"", store::FIELD, o.uuid, s(&f["uuid"]))
}
pub(super) fn record(o: &Obj) -> String {
    format!("#\"{}{}\"", store::TYPE, o.uuid)
}
fn related(h: &PHost, r: &J) -> Result<(Obj, J)> {
    let target = need(h, s(&r["target"]), Level::Viewer)?;
    let to = items(&target.data["fields"])
        .iter()
        .find(|f| f["uuid"] == r["to"])
        .context("Missing related field")?
        .clone();
    Ok((target, to))
}

fn interface(h: &PHost, o: &Obj, action: &str, name: &str, required_columns: &[String], natural_key: bool) -> Result<J> {
    let summary = action == "Summary";
    let delete = action == "Delete";
    let mut params = vec![json!({"name":"record","type":format!("{{urn:com:appian:recordtype:datatype}}{}",o.uuid)})];
    let mut fields = vec![];
    let rels = items(&o.data["relationships"]);
    for f in items(&o.data["fields"]) {
        let value = format!("ri!record[{}]", field(o, f));
        let l = label(f);
        if summary || delete {
            fields.push(format!("a!textField(label: {l}, value: {value}, readOnly: true)"));
            continue;
        }
        if (f["key"] == true && !(action == "Create" && natural_key)) || f["custom"] == true {
            continue;
        }
        let required = f["key"] == true
            || items(&o.data["constraints"]["required"]).contains(&f["name"])
            || required_columns.iter().any(|column| column.eq_ignore_ascii_case(s(&f["column"])));
        let (widget, options) = if let Some(r) = rels.iter().find(|r| r["type"] == "MANY_TO_ONE" && r["from"] == f["uuid"]) {
            let (target, to) = related(h, r)?;
            let title = items(&target.data["fields"])
                .iter()
                .find(|x| x["key"] != true && s(&x["type"]).ends_with("Text"))
                .unwrap_or(&to);
            (
                "dropdownField",
                format!(
                    ", data: {}, choiceLabel: {}, choiceValue: {}",
                    record(&target),
                    field(&target, title),
                    field(&target, &to)
                ),
            )
        } else {
            let (widget, opt) = match s(&f["type"]).rsplit('}').next().unwrap_or_default() {
                "Integer" => ("integerField", ""),
                "Decimal" => ("floatingPointField", ""),
                "Date" => ("dateField", ""),
                "DateTime" | "Datetime" => ("dateTimeField", ""),
                "Boolean" => ("radioButtonField", r#", choiceLabels: {"Yes","No"}, choiceValues: {true,false}"#),
                "User" => ("pickerFieldUsers", ", maxSelections: 1"),
                "Group" => ("pickerFieldGroups", ", maxSelections: 1"),
                _ => ("textField", ""),
            };
            (widget, opt.to_owned())
        };
        let validation = if f["key"] == true {
            format!(
                r#", validations: if(a!isNullOrEmpty({value}), {{}}, if(a!isNullOrEmpty(a!queryRecordByIdentifier(recordType: {}, identifier: {value})), {{}}, "This key already exists. Choose another key."))"#,
                record(o)
            )
        } else {
            String::new()
        };
        fields.push(format!(
            "a!{widget}(label: {l}, value: {value}, saveInto: {value}, required: {required}{options}{validation})"
        ));
    }
    let mut sections = vec![format!(
        "a!sectionLayout(label: {}, contents: {{{}}})",
        quote(&o.name),
        fields.join(",\n")
    )];
    let expression = if summary {
        for r in rels.iter().filter(|r| r["type"] == "ONE_TO_MANY") {
            let (t, to) = related(h, r)?;
            let from = items(&o.data["fields"])
                .iter()
                .find(|f| f["uuid"] == r["from"])
                .context("Missing source field")?;
            let cols = items(&t.data["fields"])
                .iter()
                .take(6)
                .map(|f| format!("a!gridColumn(label: {}, value: fv!row[{}])", label(f), field(&t, f)))
                .collect::<Vec<_>>()
                .join(", ");
            let v = format!("ri!record[{}]", field(o, from));
            sections.push(format!(r#"a!sectionLayout(label: {}, showWhen: not(a!isNullOrEmpty({v})), contents: a!gridField(data: a!recordData(recordType: {}, filters: a!queryFilter(field: {}, operator: "=", value: {v})), columns: {{{cols}}}))"#,quote(s(&r["name"])),record(&t),field(&t,&to)));
        }
        format!("{{{}}}", sections.join(",\n"))
    } else {
        params.extend([json!({"name":"isUpdate","type":"Boolean"}), json!({"name":"cancel","type":"Boolean"})]);
        let title = if delete {
            quote(&format!("Delete {}?", o.name))
        } else {
            format!(
                "if(ri!isUpdate, {}, {})",
                quote(&format!("Update {}", o.name)),
                quote(&format!("Create {}", o.name))
            )
        };
        let submit = if delete { "Delete" } else { "Submit" };
        format!(
            r#"a!formLayout(label: {title}, contents: {{{}}}, buttons: a!buttonLayout(primaryButtons: a!buttonWidget(label: "{submit}", submit: true, style: "SOLID"), secondaryButtons: a!buttonWidget(label: "Cancel", value: true, saveInto: ri!cancel, submit: true, validate: false)))"#,
            sections.join(", ")
        )
    };
    papillon_expr::parse(&expression)?;
    Ok(json!({"kind":"interface","name":name,"params":params,"expression":expression}))
}

fn model(o: &Obj, action: &str, form: &str, title: &str, id: &str, natural_key: bool) -> Result<J> {
    let delete = action == "Delete";
    let create = action == "Create";
    let mut start = format!("rule!{form}(record: pv!record, isUpdate: {}, cancel: pv!cancel)", !create);
    let mut pvs = vec![
        json!({"name":"record","type":format!("{{urn:com:appian:recordtype:datatype}}{}",o.uuid),"parameter":true}),
        json!({"name":"cancel","type":"Boolean","parameter":true}),
    ];
    // Construct the write explicitly. A supplied record cannot change the key or write calculated fields.
    let mut pairs = vec![];
    let mut key = None;
    for f in items(&o.data["fields"]) {
        let k = field(o, f);
        if f["key"] == true {
            key = Some(f);
            if create && natural_key {
                pairs.push(format!("{k}: pv!record[{k}]"))
            } else if !create {
                pairs.push(format!("{k}: pv!identifier"))
            }
        } else if !delete && f["custom"] != true {
            pairs.push(format!("{k}: pv!record[{k}]"))
        }
    }
    let key = key.context("Choose a primary key")?;
    let rt = record(o);
    let mut row = format!("{rt}({})", pairs.join(", "));
    if !create {
        pvs.push(json!({"name":"identifier","type":key["type"],"parameter":true,"required":true}));
        start = format!(r#"if(a!isNullOrEmpty(pv!identifier), a!richTextDisplayField(value: "Choose an existing record."), {start})"#);
        row = format!("if(a!isNullOrEmpty(pv!identifier), {{}}, if(a!isNullOrEmpty(a!queryRecordByIdentifier(recordType: {rt}, identifier: pv!identifier)), {{}}, {row}))");
    }
    let (kind, step) = if delete {
        ("internal3.delete_records_from_source_23r4", "Delete Records")
    } else {
        ("internal3.write_records_to_source_23r3", "Write Records")
    };
    let mut params = vec![json!({"name":"Records","type":"Any Type","expr":row})];
    if create && natural_key {
        params.push(json!({"name":"PapillonInsertOnly","type":"Boolean","expr":"true()"}));
    }
    if action == "Update" {
        pvs.push(
            json!({"name":"papillonOriginal","type":format!("{{urn:com:appian:recordtype:datatype}}{}",o.uuid),"parameter":true}),
        );
    }
    Ok(json!({"uuid":id,"name":title,"pvs":pvs,"startForm":{"expression":start},"nodes":[
    {"id":0,"name":"Start","kind":"core.0","x":80,"y":120,"to":[{"to":1}]},
    {"id":1,"name":"Cancel?","kind":"core.4","x":260,"y":120,"rules":[{"expr":"pv!cancel","to":3}],"defaultTo":2,"to":[{"to":3,"label":"Cancel"},{"to":2,"label":"Submit"}]},
    {"id":2,"name":step,"kind":kind,"x":440,"y":120,"params":params,"to":[{"to":3}]},
    {"id":3,"name":"End","kind":"core.1","x":440,"y":300}
    ]}))
}

/// Create the lookup and update the parent in the same designer transaction.
/// A choice list always owns a fresh table, even when an administrator creates it.
fn lookup(h: &PHost, o: &Obj, app: &str, spec: &J) -> Result<J> {
    let source = crate::records::Table::record(&h.reg, o)?;
    let name = s(&spec["name"]).trim();
    let label = s(&spec["label"]).trim();
    let label = if label.is_empty() { name } else { label };
    let target = s(&spec["recordType"]).trim();
    if name.is_empty()
        || name.len() > 61
        || name.starts_with(|c: char| c.is_ascii_digit())
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        bail!("Start the field name with a letter or underscore and use letters, digits and underscores")
    }
    let fk = format!("{name}Id");
    let table = format!("{}_{}", source.name, name.to_ascii_lowercase());
    if !table.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        bail!("Choose a source table named with letters, digits and underscores")
    }
    if table.len() > 63 {
        bail!("Choose a shorter name for the lookup table")
    }
    if h.c
        .borrow_mut()
        .query_opt(
            "select 1 where to_regclass('appdata.' || quote_ident($1)) is not null",
            &[&table],
        )?
        .is_some()
    {
        bail!("The table {table} already exists")
    }
    let column = h.c.borrow_mut().query_opt(
        "select 1 from pg_attribute where attrelid=to_regclass($1) and attname::text=lower($2) and not attisdropped",
        &[&source.sql(), &fk],
    )?;
    if column.is_some() {
        bail!("The column {fk} already exists")
    }
    let mut fields = items(&o.data["fields"]).to_vec();
    let mut relationships = items(&o.data["relationships"]).to_vec();
    let mut filters = items(&o.data["filters"]).to_vec();
    for filter in &mut filters {
        filter["labelExpr"] = filter["label"].clone();
    }
    if fields
        .iter()
        .chain(&relationships)
        .any(|x| [name, &fk].iter().any(|n| s(&x["name"]).eq_ignore_ascii_case(n)))
    {
        bail!("That field or relationship already exists")
    }
    let values = items(&spec["values"]);
    if !(1..=200).contains(&values.len()) {
        bail!("Enter 1 to 200 choices")
    }
    let mut distinct = std::collections::HashSet::new();
    let mut rows = Vec::new();
    for item in values {
        let v = s(item).trim();
        if v.is_empty() || v.chars().count() > 255 || !distinct.insert(v.to_lowercase()) {
            bail!("Give each choice a different value of 1 to 255 characters")
        }
        rows.push(Value::from_json(&json!({"title":v})));
    }
    let id = create_object(
        h,
        &json!({"kind":"recordType","app":app,"table":table,"name":target,"plural":format!("{target}s")}),
        true,
    )?;
    let reg = store::Store::default().fresh(&mut h.c.borrow_mut())?;
    let mut stage = h.scoped(reg.clone(), h.user.clone());
    stage.current = reg;
    let related = need(&stage, &id, Level::Editor)?;
    let lookup = crate::records::Table::record(&stage.reg, &related)?;
    stage.insert_rows(&lookup, &Value::list(rows))?;
    let field = new::id();
    let rel = new::id();
    fields.push(json!({"uuid":field,"name":fk,"label":label,"type":"Integer"}));
    relationships.push(
        json!({"uuid":rel,"name":name,"type":"MANY_TO_ONE","target":id,"from":field,"to":lookup.col("id")?.uuid}),
    );
    filters.push(
        json!({"name":name,"label":label,"field":format!("{rel}/{}",lookup.col("title")?.uuid),"multiple":true}),
    );
    let version = save(
        &stage,
        &o.uuid,
        &json!({"version":o.version,"lists":{"fields":fields,"relationships":relationships,"filters":filters}}),
    )?;
    store::audit(
        &mut **h.c.borrow_mut(),
        &h.user.username,
        "create",
        &id,
        &format!("Choice list with {} rows for {}", values.len(), o.uuid),
    )?;
    store::audit(
        &mut **h.c.borrow_mut(),
        &h.user.username,
        "record.lookup",
        &o.uuid,
        name,
    )?;
    Ok(json!({"version":version,"lookup":id}))
}

/// Match the initials suggested by Designer when Application Properties has no prefix.
pub(super) fn object_prefix(app: &Obj) -> String {
    let prefix = s(&app.data["prefix"]);
    if !prefix.is_empty() { return prefix.to_owned() }
    app.name.split_whitespace().filter_map(|w| w.chars().next()).take(3).collect::<String>().to_uppercase()
}

/// Only use a conventional folder if it belongs to this application.
pub(super) fn set_folder(h: &PHost, app: &str, spec: &mut J) -> Result<()> {
    let (kind, suffix) = match s(&spec["kind"]) {
        "interface" | "rule" | "constant" => ("rulesFolder", "Rules & Constants"),
        "processModel" => ("processModelFolder", "Process Models"),
        _ => return Ok(()),
    };
    let a = need(h, app, Level::Editor)?;
    let prefix = s(&a.data["prefix"]);
    let prefix = if prefix.is_empty() { &a.name } else { prefix };
    if let Some(folder) = h.reg.named(kind, &format!("{prefix} {suffix}")) {
        if h.c
            .borrow_mut()
            .query_opt("select 1 from pp_member where app=$1 and uuid=$2", &[&app, &folder.uuid])?
            .is_some()
        {
            spec["parent"] = json!(folder.uuid);
        }
    }
    Ok(())
}

pub(super) fn build(h: &PHost, id: &str, j: &J) -> Result<J> {
    build_with_prefix(h, id, j, None)
}

pub(super) fn build_with_prefix(h: &PHost, id: &str, j: &J, planned: Option<&str>) -> Result<J> {
    h.c.borrow_mut().execute("select pg_advisory_xact_lock(7271002)", &[])?;
    let registry = store::Store::default();
    let refresh = || -> Result<PHost<'_>> {
        let reg = registry.fresh(&mut h.c.borrow_mut())?;
        let mut scoped = h.scoped(reg.clone(), h.user.clone());
        scoped.current = reg;
        Ok(scoped)
    };
    let stage = refresh()?;
    let o = need(&stage, id, Level::Editor)?;
    if o.kind != "recordType" {
        bail!("Choose a record type")
    }
    if j["version"] != o.version {
        return crate::merge::conflict();
    }
    let apps: Vec<String> =
        h.c.borrow_mut()
            .query("select app from pp_member where uuid=$1", &[&id])?
            .iter()
            .map(|r| r.get(0))
            .collect();
    let app = match apps.as_slice() {
        [a] => a,
        _ => apps
            .iter()
            .find(|a| j["app"] == **a)
            .context("Open this record type from its application")?,
    };
    let a = need(&stage, app, Level::Editor)?;
    if j["lookup"].is_object() {
        return lookup(&stage, &o, app, &j["lookup"]);
    }
    let prefix = s(&a.data["prefix"]);
    let prefix = if prefix.is_empty() { &a.name } else { prefix };
    let prefix = planned.unwrap_or(prefix);
    let n = o.name.strip_prefix(&format!("{prefix} ")).unwrap_or(&o.name);
    let base = format!("{prefix}_{n}").replace(|c: char| !c.is_ascii_alphanumeric() && c != '_', "");
    let settings = crate::design::settings(&stage, app)?;
    let groups = ["adminsGroup", "usersGroup"]
        .iter()
        .filter_map(|k| settings[*k].as_str())
        .filter(|g| !g.is_empty())
        .map(quote)
        .collect::<Vec<_>>();
    let visible = if groups.is_empty() {
        "true()".into()
    } else {
        format!(
            "or(isUserSystemAdministrator(loggedInUser()), a!isUserMemberOfGroup(loggedInUser(), {{{}}}))",
            groups.join(", ")
        )
    };
    let make = |mut spec: J| -> Result<String> {
        set_folder(&stage, app, &mut spec)?;
        spec["app"] = json!(app);
        let kind = s(&spec["kind"]);
        let name = s(&spec["name"]);
        if stage.reg.named(kind, name).is_some() {
            return deny(409, format!("{name} already exists"));
        }
        let uuid = create_object(&stage, &spec, true)?;
        store::audit(&mut **h.c.borrow_mut(), &h.user.username, "create", &uuid, "Generate from record type")?;
        Ok(uuid)
    };
    let mut lists = json!({});
    if j["summary"] == true {
        let mut views = items(&o.data["views"]).to_vec();
        let mut view = if let Some(i) = views.iter().position(|v| v["url"] == "summary") {
            views.remove(i)
        } else {
            json!({"name":"\"Summary\"","url":"summary"})
        };
        if !s(&view["ui"]).trim().is_empty() {
            return deny(409, "Summary already has an interface");
        }
        let form = format!("{base}_Summary");
        make(interface(&stage, &o, "Summary", &form, &[], false)?)?;
        view["ui"] = json!(format!("rule!{form}(record: rv!record)"));
        views.insert(0, view);
        lists["views"] = json!(views);
    }
    let mut actions = items(&o.data["actions"]).to_vec();
    let mut required = Vec::new();
    let mut natural_key = false;
    if !items(&j["actions"]).is_empty() {
        let table = crate::records::Table::record(&stage.reg, &o)?;
        // Imported tables may have required columns outside Papillon's constraints.
        for row in h.c.borrow_mut().query(
            "select a.attname::text, a.attnotnull, r.relkind in ('v','m'), not a.atthasdef and a.attidentity = '' from pg_attribute a
             join pg_class r on a.attrelid=r.oid where r.oid=to_regclass($1) and a.attnum>0 and not a.attisdropped",
            &[&table.sql()],
        )? {
            if row.get::<_, bool>(2) {
                bail!("Choose a writable table for record actions")
            }
            if row.get::<_, bool>(3) && table.cols.iter().any(|c| c.key && c.column == row.get::<_, String>(0)) {
                natural_key = true;
            }
            if row.get::<_, bool>(1) {
                required.push(row.get::<_, String>(0))
            }
        }
    }
    for op in ["Create", "Update", "Delete"]
        .into_iter()
        .filter(|op| items(&j["actions"]).contains(&json!(op)))
    {
        let title = format!("{op} {n}");
        let key = op.to_lowercase();
        if actions
            .iter()
            .any(|x| s(&x["key"]).eq_ignore_ascii_case(&key) || s(&x["title"]).eq_ignore_ascii_case(&title))
        {
            return deny(409, format!("{title} already exists"));
        }
        let form = format!("{base}_{op}");
        make(interface(&stage, &o, op, &form, &required, natural_key)?)?;
        let pm = format!("{prefix} {title}");
        let uuid = make(json!({"kind":"processModel","name":pm}))?;
        let next = refresh()?;
        let m = need(&next, &uuid, Level::Editor)?;
        let mut patch = json!({"version":m.version,"model":model(&o,op,&form,&pm,&uuid,natural_key)?});
        let mut visible = visible.clone();
        if op == "Delete" {
            // Restrict direct process starts too. Keep the model owner's administration rights.
            let mut roles = m.data["roles"].clone();
            for (role, grants) in roles.as_object_mut().context("Missing process roles")? {
                if role == "public" {
                    continue;
                }
                grants["inherit"] = json!(false);
                grants["all"] = json!(false);
                if !role.to_lowercase().contains("admin") {
                    grants["groups"] = json!([]);
                    grants["users"] = json!([]);
                }
            }
            patch["roles"] = roles;
            let admins = s(&settings["adminsGroup"]);
            visible = if admins.is_empty() {
                "isUserSystemAdministrator(loggedInUser())".into()
            } else {
                format!(
                    "or(isUserSystemAdministrator(loggedInUser()), a!isUserMemberOfGroup(loggedInUser(), {{{}}}))",
                    quote(admins)
                )
            };
        }
        save(&next, &uuid, &patch)?;
        let context = match op {
            "Create" => "a!map(record: a!map())",
            "Update" => "a!map(record: rv!record, identifier: rv!identifier, papillonOriginal: rv!record)",
            _ => "a!map(record: rv!record, identifier: rv!identifier)",
        };
        actions.push(json!({"key":key,"title":title,"list":op=="Create","target":uuid,"context":context,"visible":visible}));
    }
    if actions.len() > items(&o.data["actions"]).len() {
        lists["actions"] = json!(actions)
    }
    if lists == json!({}) {
        bail!("Choose at least one action")
    }
    let version = save(&refresh()?, id, &json!({"version":o.version,"lists":lists}))?;
    Ok(json!({"version":version}))
}
