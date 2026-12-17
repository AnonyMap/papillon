//! Evidence in the current training database. Never evaluate learner expressions or start work.
use crate::{config::Config, db::Conn, terms::term};
use anyhow::{bail, Result};
use papillon_expr::lexer::{lex, Tok};
use serde::Serialize;
use serde_json::Value as J;
use std::collections::HashMap;

#[derive(Serialize)]
pub struct Report {
    pub heading: String,
    pub labs: Vec<Lab>,
}

impl Report {
    fn lab(&mut self, title: &'static str) -> &mut Lab {
        self.labs.push(Lab { number: self.labs.len() + 1, title, done: vec![], missing: vec![] });
        self.labs.last_mut().unwrap()
    }
}

#[derive(Serialize)]
pub struct Lab {
    pub number: usize,
    pub title: &'static str,
    pub done: Vec<String>,
    pub missing: Vec<String>,
}
impl Lab {
    fn check(&mut self, ok: bool, item: impl Into<String>) {
        if ok { &mut self.done } else { &mut self.missing }.push(item.into());
    }
}

#[derive(Default)]
struct Object {
    id: String,
    data: J,
}
impl Object {
    fn items(&self, key: &str) -> impl Iterator<Item = &J> {
        self.data[key].as_array().into_iter().flatten()
    }
    fn field(&self, column: &str) -> Option<&str> {
        self.items("fields").find(|f| f["column"] == column)?["uuid"].as_str()
    }
    fn page(&self, name: &str, kind: &str, target: &Self) -> bool {
        !target.id.is_empty()
            && self
                .items("pages")
                .any(|p| p["name"] == name && p["targetType"] == kind && p["target"] == target.id && p["hidden"] != true)
    }
    // A comment or a pasted example inside a label is not a field or an object reference.
    fn tokens(&self) -> Vec<Tok> {
        let src = self.data["definition"].as_str().unwrap_or_default();
        lex(src)
            .unwrap_or_default()
            .into_iter()
            .map(|t| match t.tok {
                Tok::Name(n) => Tok::Name(n.to_ascii_lowercase()),
                tok => tok,
            })
            .collect()
    }
}

pub fn check(cfg: &Config, c: &mut Conn) -> Result<Report> {
    let mode = cfg.effective(c, "ui.terminology")?;
    let mut t = c.transaction()?;
    t.batch_execute("set transaction isolation level repeatable read, read only")?;
    // A prefix is not unique. Prefer the guide's name and never combine two learners' objects.
    let apps = t.query(
        "select uuid,name,lower(name)='wheel desk' as exact from pp_object
        where not deleted and kind='application' and (lower(name)='wheel desk' or upper(data->>'prefix')='WD')
        order by exact desc limit 2",
        &[],
    )?;
    if apps.len() == 2 && apps[0].get::<_, bool>(2) == apps[1].get::<_, bool>(2) {
        bail!("Several applications match. Give just one the name Wheel Desk")
    }
    let app: Option<String> = apps.first().map(|r| r.get(0));
    let name: &str = apps.first().map_or("Wheel Desk", |r| r.get(1));
    let mut objects = HashMap::new();
    let mut repair = None;
    for row in t.query(
        "select kind,name,uuid,data,case when name='WD Repair' then xml else '' end
            from pp_member join pp_object using(uuid) where app=$1 and not deleted
            and (name like 'WD %' or left(name,3)='WD_')",
        &[&app],
    )? {
        let kind: String = row.get(0);
        let name: String = row.get(1);
        if kind == "processModel" && name == "WD Repair" {
            repair = papillon_process::parse(row.get(4)).ok();
        }
        objects.insert((kind, name), Object { id: row.get(2), data: row.get(3) });
    }
    let users = objects.get(&("group".into(), "WD Users".into())).map(|o| o.id.as_str());
    let mut crews = HashMap::new();
    for row in t.query(
        "select name,uuid,exists(select 1 from pp_group_member m
            where m.member=o.uuid and m.grp=$1 and m.is_group) from pp_object o
        where not deleted and kind='group' and name in ('KC Dispatchers','KC Mechanics','KC Supervisors')",
        &[&users],
    )? {
        crews.insert(row.get(0), (row.get(1), row.get(2)));
    }

    // The ZIP filename is arbitrary. An inspection, export or unchanged re-import isn't a deployment.
    let line = format!("IMPORTED {:<16} {name}", "application");
    let imported = app.is_some()
        && t.query_opt(
            "select 1 from pp_deployment where kind='import' and status='COMPLETED'
        and $1 = any(string_to_array(log,chr(10))) limit 1",
            &[&line],
        )?
        .is_some();
    t.commit()?;
    let work = Work { objects, crews, repair, imported };
    Ok(work.report(&mode, app.as_ref().map(|_| name)))
}

#[derive(Default)]
struct Work {
    objects: HashMap<(String, String), Object>,
    crews: HashMap<String, (String, bool)>, // group UUID and direct membership in WD Users
    repair: Option<papillon_process::Model>,
    imported: bool,
}

impl Work {
    fn report(&self, mode: &str, application: Option<&str>) -> Report {
        let name = application.unwrap_or("Wheel Desk");
        let mut report = Report { heading: format!("{} · {name} · Associate labs", term(mode, "designer")), labs: Vec::new() };
        let absent = Object::default();
        let get = |kind: &str, name: &str| self.objects.get(&(kind.to_owned(), name.to_owned())).unwrap_or(&absent);
        let one = report.lab("Create the application");
        one.check(application.is_some(), format!("{name} application"));
        for (kind, name) in [
            ("group", "WD Administrators"),
            ("group", "WD Users"),
            ("group", "WD Pilot"),
            ("rulesFolder", "WD Rules & Constants"),
            ("processModelFolder", "WD Process Models"),
            ("communityKnowledgeCenter", "WD Knowledge Center"),
        ] {
            one.check(!get(kind, name).id.is_empty(), name);
        }

        let two = report.lab("Give the crews access");
        for crew in ["KC Dispatchers", "KC Mechanics", "KC Supervisors"] {
            two.check(self.crews.get(crew).is_some_and(|(_, member)| *member), format!("{crew} in WD Users"));
        }

        let three = report.lab("Use the fleet tables");
        for label in ["State", "Style", "Hub", "Visit", "Cycle"] {
            let table = format!("kc_{}", label.to_ascii_lowercase());
            let rt = get("recordType", &format!("WD {label}"));
            three.check(
                rt.data["sourceType"] == "RDBMS_TABLE"
                    && rt.data["source"] == format!("{table}@jdbc/Appian")
                    && rt.items("fields").any(|f| f["key"] == true && f["column"] == "id"),
                format!("WD {label} from {table} with id as the key"),
            );
        }
        let cycle = get("recordType", "WD Cycle");
        let four = report.lab("Connect WD Cycle");
        for (rel, label, from, to) in [
            ("state", "State", "state_id", "id"),
            ("style", "Style", "style_id", "id"),
            ("hub", "Hub", "hub_id", "id"),
            ("visits", "Visit", "id", "cycle_id"),
        ] {
            let target = get("recordType", &format!("WD {label}"));
            let kind = if rel == "visits" { "ONE_TO_MANY" } else { "MANY_TO_ONE" };
            let link = cycle.items("relationships").find(|r| {
                r["name"] == rel
                    && r["type"] == kind
                    && r["target"] == target.id
                    && cycle.field(from).is_some_and(|id| r["from"] == id)
                    && target.field(to).is_some_and(|id| r["to"] == id)
            });
            four.check(link.is_some(), format!("{rel} from {from} to WD {label}.{to}"));
            if rel == "state" {
                four.check(
                    link.and_then(|r| r["uuid"].as_str()).is_some_and(|id| {
                        cycle
                            .items("filters")
                            .any(|f| f["name"] == "state" && f["field"].as_str().and_then(|s| s.split('/').next()) == Some(id))
                    }),
                    "State user filter",
                );
            }
        }

        let five = report.lab("Generate actions and summary");
        for action in ["Create", "Update", "Delete"] {
            let model = get("processModel", &format!("WD {action} Cycle"));
            five.check(
                model.data["published"] == true
                    && !get("interface", &format!("WD_Cycle_{action}")).id.is_empty()
                    && cycle.items("actions").any(|a| a["key"] == action.to_ascii_lowercase() && a["target"] == model.id),
                format!("{action} Cycle action, form and published process"),
            );
        }
        let summary = get("interface", "WD_Cycle_Summary");
        five.check(
            !summary.id.is_empty()
                && cycle.items("views").any(|v| {
                    v["url"] == "summary"
                        && v["ui"].as_str().is_some_and(|s| papillon_expr::refs::references(s).contains(&summary.id))
                }),
            "WD_Cycle_Summary view",
        );

        let six = report.lab("Build the estimate form");
        let form = get("interface", "WD_Estimate");
        let tokens = form.tokens();
        let uses = |name: &str| tokens.contains(&Tok::Name(name.into()));
        six.check(uses("a!formlayout") && uses("a!buttonwidget"), "WD_Estimate form with a button");
        six.check(
            uses("a!dropdownfield")
                && uses("ri!cycleid")
                && !cycle.id.is_empty()
                && tokens.contains(&Tok::Ref(format!("urn:appian:record-type:v1:{}", cycle.id))),
            "Bicycle dropdown using WD Cycle",
        );
        six.check(uses("a!integerfield") && uses("ri!amount"), "Credits field using amount");
        for input in ["cycleId", "amount"] {
            six.check(
                form.items("params").any(|p| {
                    p["name"] == input && p["type"].as_str().is_some_and(|ty| ty.ends_with("}int") || ty.ends_with("}Integer"))
                }),
                format!("Integer input {input}"),
            );
        }

        let seven = report.lab("Route an estimate");
        let model = get("processModel", "WD Repair");
        seven.check(model.data["published"] == true, "WD Repair published");
        seven.check(
            !form.id.is_empty()
                && self.repair.as_ref().and_then(|m| m.start_form.as_ref()).is_some_and(|f| {
                    f.interface.as_ref() == Some(&form.id) || papillon_expr::refs::references(&f.expression).contains(&form.id)
                }),
            "WD_Estimate as the start form",
        );
        let supervisor = self.crews.get("KC Supervisors").map(|(id, _)| id.as_str());
        let nodes = self.repair.as_ref().map_or(&[][..], |m| m.nodes.as_slice());
        let review = nodes.iter().find(|n| n.kind == "internal.17" && n.name == "Review quote");
        let mail = nodes.iter().find(|n| n.kind == "internal3.sendemail3");
        seven.check(
            review.is_some_and(|n| n.assignees.iter().any(|a| a.kind == "group" && Some(a.value.as_str()) == supervisor)),
            "Review quote assigned to KC Supervisors",
        );
        seven.check(mail.is_some(), "Send email step");
        seven.check(
            nodes.iter().any(|n| {
                n.kind == "core.4"
                    && mail.is_some_and(|m| n.default_to == Some(m.id))
                    && review.is_some_and(|task| n.rules.iter().any(|r| r.to == task.id && !r.expr.is_empty()))
            }),
            "XOR gateway with a review condition and email as the default",
        );

        let eight = report.lab("Open the workshop");
        let site = get("site", "WD Workshop");
        eight.check(site.data["urlStub"] == "wd-workshop", "WD Workshop at wd-workshop");
        eight.check(site.page("Fleet", "RecordType", cycle), "Fleet page showing WD Cycle");
        eight.check(site.page("Estimate", "ProcessModel", model), "Estimate page starting WD Repair");

        let nine = report.lab("Count acquisitions by year");
        let chart = get("interface", "WD_Acquisitions");
        let tokens = chart.tokens();
        nine.check(
            tokens.contains(&Tok::Name("a!columnchartfield".into()))
                && tokens.contains(&Tok::Name("a!queryrecordtype".into()))
                && cycle
                    .field("acquired")
                    .is_some_and(|id| tokens.contains(&Tok::Ref(format!("urn:appian:record-field:v1:{}/{id}", cycle.id)))),
            "WD_Acquisitions chart using WD Cycle acquisition dates",
        );
        nine.check(
            tokens.contains(&Tok::Str("YEAR".into())) && tokens.contains(&Tok::Str("COUNT".into())),
            "Count grouped by year",
        );
        nine.check(site.page("Acquisitions", "Interface", chart), "Acquisitions page showing WD_Acquisitions");

        let ten = report.lab("Deploy to a second environment");
        ten.check(self.imported, "Successful application import here (run this check on the target)");
        report
    }
}

#[test]
fn partial_work() {
    use serde_json::json;
    let mut work = Work::default();
    let mut add = |kind: &str, name: &str, id: &str, data| {
        work.objects.insert((kind.into(), name.into()), Object { id: id.into(), data });
    };
    add(
        "recordType",
        "WD Cycle",
        "cycle",
        json!({
            "fields": [{"column":"id","uuid":"pk"}],
            "relationships": [{"name":"visits","type":"ONE_TO_MANY","target":"visit","from":"pk","to":"wrong"}],
            "actions": [{"key":"create","target":"other"}]
        }),
    );
    add("recordType", "WD Visit", "visit", json!({"fields":[{"column":"cycle_id","uuid":"fk"}]}));
    add("processModel", "WD Create Cycle", "create", json!({"published":true}));
    add("interface", "WD_Cycle_Create", "form", json!({}));
    add("interface", "WD_Estimate", "estimate", json!({"definition":"/* a!formLayout(a!buttonWidget()) */ 1"}));
    add("processModel", "WD Repair", "repair", json!({"published":false}));
    add(
        "site",
        "WD Workshop",
        "site",
        json!({
            "urlStub":"wd-workshop",
            "pages":[{"name":"Fleet","targetType":"RecordType","target":"cycle"},
                     {"name":"Estimate","targetType":"ProcessModel","target":"create"}]
        }),
    );
    let report = work.report("papillon", Some("Wheel Desk"));
    for n in 4..=7 {
        assert!(report.labs[n - 1].done.is_empty());
    }
    assert_eq!(report.labs[7].missing, ["Estimate page starting WD Repair"]);
    let cycle = work.objects.get_mut(&("recordType".into(), "WD Cycle".into())).unwrap();
    cycle.data["relationships"][0]["to"] = json!("fk");
    cycle.data["actions"][0]["target"] = json!("create");
    let fixed = work.report("industry", Some("Wheel Desk"));
    assert_eq!(fixed.labs[3].done, ["visits from id to WD Visit.cycle_id"]);
    assert_eq!(fixed.labs[4].done.len(), 1);
}
