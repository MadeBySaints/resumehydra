//! Export to the open [JSON Resume](https://jsonresume.org/schema) schema.
//! Dates are written only when they look like ISO 8601 (YYYY, YYYY-MM or
//! YYYY-MM-DD), because the schema expects that shape. Free-text dates are
//! kept in the native `.resumehydra.json` file and in the readable exports.

use serde_json::{json, Map, Value};

use crate::model::ResumeDocument;

/// Accept only date-like strings: YYYY, YYYY-MM, or YYYY-MM-DD.
fn iso_date(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let digits = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    let parts: Vec<&str> = s.split('-').collect();
    let ok = match parts.as_slice() {
        [y] => y.len() == 4 && digits(y),
        [y, m] => y.len() == 4 && m.len() == 2 && digits(y) && digits(m),
        [y, m, d] => {
            y.len() == 4 && m.len() == 2 && d.len() == 2 && digits(y) && digits(m) && digits(d)
        }
        _ => false,
    };
    if ok {
        Some(s.to_string())
    } else {
        None
    }
}

fn insert_str(map: &mut Map<String, Value>, key: &str, value: &str) {
    if !value.trim().is_empty() {
        map.insert(key.to_string(), Value::from(value.to_string()));
    }
}

fn insert_list(map: &mut Map<String, Value>, key: &str, values: &[String]) {
    let items: Vec<&str> = values
        .iter()
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .collect();
    if !items.is_empty() {
        map.insert(key.to_string(), json!(items));
    }
}

/// Convert a document to a JSON Resume value.
pub fn to_jsonresume(doc: &ResumeDocument) -> Value {
    let b = &doc.basics;

    // basics
    let mut basics = Map::new();
    insert_str(&mut basics, "name", &b.name);
    insert_str(&mut basics, "label", &b.headline);
    insert_str(&mut basics, "email", &b.email);
    insert_str(&mut basics, "phone", &b.phone);
    insert_str(&mut basics, "url", &b.website);
    insert_str(&mut basics, "summary", &doc.summary);
    if !b.location.trim().is_empty() {
        basics.insert("location".into(), json!({ "address": b.location }));
    }
    let profiles: Vec<Value> = b
        .profiles
        .iter()
        .filter(|p| {
            !(p.network.trim().is_empty() && p.username.trim().is_empty() && p.url.trim().is_empty())
        })
        .map(|p| {
            let mut m = Map::new();
            insert_str(&mut m, "network", &p.network);
            insert_str(&mut m, "username", &p.username);
            insert_str(&mut m, "url", &p.url);
            Value::Object(m)
        })
        .collect();
    if !profiles.is_empty() {
        basics.insert("profiles".into(), Value::Array(profiles));
    }

    let mut root = Map::new();
    root.insert("$schema".into(), json!("https://jsonresume.org/schema"));
    root.insert("basics".into(), Value::Object(basics));

    // work
    let work: Vec<Value> = doc
        .experience
        .iter()
        .filter_map(|e| {
            let mut w = Map::new();
            insert_str(&mut w, "name", &e.company);
            insert_str(&mut w, "position", &e.role);
            insert_str(&mut w, "location", &e.location);
            if let Some(start) = iso_date(&e.start) {
                w.insert("startDate".into(), Value::from(start));
            }
            let current = e.is_current || e.end.trim().eq_ignore_ascii_case("present");
            if !current {
                if let Some(end) = iso_date(&e.end) {
                    w.insert("endDate".into(), Value::from(end));
                }
            }
            insert_str(&mut w, "summary", &e.summary);
            insert_list(&mut w, "highlights", &e.bullets);
            if w.is_empty() {
                None
            } else {
                Some(Value::Object(w))
            }
        })
        .collect();
    if !work.is_empty() {
        root.insert("work".into(), Value::Array(work));
    }

    // projects
    let projects: Vec<Value> = doc
        .projects
        .iter()
        .filter_map(|p| {
            let mut m = Map::new();
            insert_str(&mut m, "name", &p.name);
            insert_str(&mut m, "description", &p.summary);
            insert_list(&mut m, "highlights", &p.highlights);
            insert_list(&mut m, "keywords", &p.tech);
            insert_str(&mut m, "url", &p.url);
            if m.is_empty() {
                None
            } else {
                Some(Value::Object(m))
            }
        })
        .collect();
    if !projects.is_empty() {
        root.insert("projects".into(), Value::Array(projects));
    }

    // education
    let education: Vec<Value> = doc
        .education
        .iter()
        .filter_map(|e| {
            let mut m = Map::new();
            insert_str(&mut m, "institution", &e.institution);
            insert_str(&mut m, "studyType", &e.degree);
            if let Some(start) = iso_date(&e.start) {
                m.insert("startDate".into(), Value::from(start));
            }
            if let Some(end) = iso_date(&e.end) {
                m.insert("endDate".into(), Value::from(end));
            }
            if m.is_empty() {
                None
            } else {
                Some(Value::Object(m))
            }
        })
        .collect();
    if !education.is_empty() {
        root.insert("education".into(), Value::Array(education));
    }

    // skills
    let skills: Vec<Value> = doc
        .skills
        .iter()
        .filter_map(|g| {
            let mut m = Map::new();
            insert_str(&mut m, "name", &g.name);
            insert_list(&mut m, "keywords", &g.keywords);
            if m.is_empty() {
                None
            } else {
                Some(Value::Object(m))
            }
        })
        .collect();
    if !skills.is_empty() {
        root.insert("skills".into(), Value::Array(skills));
    }

    // certificates
    let certificates: Vec<Value> = doc
        .certifications
        .iter()
        .filter_map(|c| {
            let mut m = Map::new();
            insert_str(&mut m, "name", &c.name);
            insert_str(&mut m, "issuer", &c.issuer);
            insert_str(&mut m, "date", &c.date);
            insert_str(&mut m, "url", &c.url);
            if m.is_empty() {
                None
            } else {
                Some(Value::Object(m))
            }
        })
        .collect();
    if !certificates.is_empty() {
        root.insert("certificates".into(), Value::Array(certificates));
    }

    Value::Object(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    #[test]
    fn iso_dates_only() {
        assert_eq!(iso_date("2021"), Some("2021".into()));
        assert_eq!(iso_date("2021-06"), Some("2021-06".into()));
        assert_eq!(iso_date("2021-06-15"), Some("2021-06-15".into()));
        assert_eq!(iso_date("February 2019"), None);
        assert_eq!(iso_date("[2017]"), None);
        assert_eq!(iso_date("present"), None);
        assert_eq!(iso_date(""), None);
    }

    #[test]
    fn maps_sections_to_json_resume_fields() {
        let mut doc = ResumeDocument::new("Alex Rivera");
        doc.basics.name = "Alex Rivera".into();
        doc.basics.headline = "Developer".into();
        doc.basics.email = "alex@example.com".into();
        doc.basics.location = "Erie, PA".into();
        doc.basics.profiles.push(Profile {
            network: "GitHub".into(),
            username: "alexr".into(),
            url: "github.com/alexr".into(),
        });
        doc.summary = "Short summary.".into();
        doc.skills.push(SkillGroup {
            name: "Languages".into(),
            keywords: vec!["Rust".into(), "SQL".into()],
        });
        doc.experience.push(ExperienceEntry {
            id: "e1".into(),
            company: "Example Works".into(),
            role: "Developer".into(),
            start: "2021-03".into(),
            end: String::new(),
            is_current: true,
            summary: "Builds tools.".into(),
            bullets: vec!["Did a thing.".into()],
            ..Default::default()
        });
        doc.experience.push(ExperienceEntry {
            id: "e2".into(),
            company: "Old Mill".into(),
            role: "Intern".into(),
            start: "2020".into(),
            end: "2021".into(),
            ..Default::default()
        });
        doc.education.push(EducationEntry {
            institution: "Example College".into(),
            degree: "Associate degree".into(),
            end: "2019".into(),
            ..Default::default()
        });
        doc.certifications.push(Certification {
            name: "First Aid".into(),
            issuer: "Red Cross".into(),
            date: "2020".into(),
            ..Default::default()
        });

        let value = to_jsonresume(&doc);
        assert_eq!(value["$schema"], "https://jsonresume.org/schema");
        assert_eq!(value["basics"]["name"], "Alex Rivera");
        assert_eq!(value["basics"]["label"], "Developer");
        assert_eq!(value["basics"]["location"]["address"], "Erie, PA");
        assert_eq!(value["basics"]["profiles"][0]["network"], "GitHub");
        assert_eq!(value["basics"]["summary"], "Short summary.");
        assert_eq!(value["work"][0]["name"], "Example Works");
        assert_eq!(value["work"][0]["position"], "Developer");
        assert_eq!(value["work"][0]["startDate"], "2021-03");
        assert!(value["work"][0].get("endDate").is_none());
        assert_eq!(value["work"][0]["highlights"][0], "Did a thing.");
        assert_eq!(value["work"][1]["endDate"], "2021");
        assert_eq!(value["education"][0]["studyType"], "Associate degree");
        assert_eq!(value["education"][0]["endDate"], "2019");
        assert_eq!(value["skills"][0]["keywords"][0], "Rust");
        assert_eq!(value["certificates"][0]["issuer"], "Red Cross");
    }

    #[test]
    fn non_iso_dates_are_not_written_as_iso_fields() {
        let mut doc = ResumeDocument::new("Free dates");
        doc.experience.push(ExperienceEntry {
            id: "e1".into(),
            company: "Example".into(),
            role: "Lead".into(),
            start: "2017".into(),
            end: "present".into(),
            is_current: true,
            ..Default::default()
        });
        let value = to_jsonresume(&doc);
        // A four-digit year is ISO enough.
        assert_eq!(value["work"][0]["startDate"], "2017");
        assert!(value["work"][0].get("endDate").is_none());

        let mut doc2 = ResumeDocument::new("Free text dates");
        doc2.experience.push(ExperienceEntry {
            id: "e1".into(),
            company: "Example".into(),
            role: "Lead".into(),
            start: "February 2019".into(),
            end: "May 2022".into(),
            ..Default::default()
        });
        let value2 = to_jsonresume(&doc2);
        assert!(value2["work"][0].get("startDate").is_none());
        assert!(value2["work"][0].get("endDate").is_none());
    }
}
