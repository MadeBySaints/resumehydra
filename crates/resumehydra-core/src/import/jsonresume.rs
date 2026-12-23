//! Import from the open [JSON Resume](https://jsonresume.org/schema) schema.

use serde_json::{Map, Value};

use super::ImportError;
use crate::model::*;

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn field(map: &Map<String, Value>, key: &str) -> String {
    text(map.get(key))
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| match item {
                    Value::String(s) => Some(s.trim().to_string()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn array<'a>(map: &'a Map<String, Value>, key: &str) -> &'a [Value] {
    map.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Convert a JSON Resume value into a ResumeHydra document.
pub fn from_jsonresume(value: &Value) -> Result<ResumeDocument, ImportError> {
    let root = value
        .as_object()
        .ok_or_else(|| ImportError("JSON Resume data must be a JSON object".into()))?;

    let name = root
        .get("basics")
        .and_then(Value::as_object)
        .map(|b| field(b, "name"))
        .unwrap_or_default();
    let title = if name.is_empty() {
        "Imported resume".to_string()
    } else {
        name.clone()
    };
    let mut doc = ResumeDocument::new(title);

    // basics
    if let Some(basics) = root.get("basics").and_then(Value::as_object) {
        doc.basics.name = field(basics, "name");
        doc.basics.headline = field(basics, "label");
        doc.basics.email = field(basics, "email");
        doc.basics.phone = field(basics, "phone");
        doc.basics.website = field(basics, "url");
        doc.basics.location = match basics.get("location") {
            Some(Value::String(s)) => s.trim().to_string(),
            Some(Value::Object(loc)) => {
                let parts: Vec<String> = ["address", "city", "region", "postalCode", "countryCode"]
                    .iter()
                    .map(|k| field(loc, k))
                    .filter(|s| !s.is_empty())
                    .collect();
                parts.join(", ")
            }
            _ => String::new(),
        };
        doc.summary = field(basics, "summary");
        for profile in array(basics, "profiles") {
            let Some(p) = profile.as_object() else {
                continue;
            };
            let profile = Profile {
                network: field(p, "network"),
                username: field(p, "username"),
                url: field(p, "url"),
            };
            if !(profile.network.is_empty()
                && profile.username.is_empty()
                && profile.url.is_empty())
            {
                doc.basics.profiles.push(profile);
            }
        }
    }
    if doc.summary.is_empty() {
        doc.summary = field(root, "summary");
    }

    // work -> experience
    for item in array(root, "work") {
        let Some(w) = item.as_object() else {
            continue;
        };
        let mut entry = ExperienceEntry::new();
        entry.company = {
            let name = field(w, "name");
            if name.is_empty() {
                field(w, "company")
            } else {
                name
            }
        };
        entry.role = {
            let position = field(w, "position");
            if position.is_empty() {
                field(w, "role")
            } else {
                position
            }
        };
        entry.location = field(w, "location");
        entry.start = field(w, "startDate");
        let end = field(w, "endDate");
        if end.eq_ignore_ascii_case("present") {
            entry.is_current = true;
            entry.end = "present".into();
        } else if end.is_empty() {
            entry.is_current = !entry.start.is_empty();
            entry.end = String::new();
        } else {
            entry.end = end;
        }
        entry.summary = {
            let summary = field(w, "summary");
            if summary.is_empty() {
                field(w, "description")
            } else {
                summary
            }
        };
        entry.bullets = string_list(w.get("highlights"));
        let has_content = !(entry.company.is_empty()
            && entry.role.is_empty()
            && entry.start.is_empty()
            && entry.end.is_empty()
            && entry.summary.is_empty()
            && entry.bullets.is_empty());
        if has_content {
            doc.experience.push(entry);
        }
    }

    // projects
    for item in array(root, "projects") {
        let Some(p) = item.as_object() else {
            continue;
        };
        let mut entry = ProjectEntry::new();
        entry.name = field(p, "name");
        entry.summary = field(p, "description");
        entry.highlights = string_list(p.get("highlights"));
        entry.tech = string_list(p.get("keywords"));
        entry.url = field(p, "url");
        if !(entry.name.is_empty()
            && entry.summary.is_empty()
            && entry.highlights.is_empty()
            && entry.tech.is_empty()
            && entry.url.is_empty())
        {
            doc.projects.push(entry);
        }
    }

    // education
    for item in array(root, "education") {
        let Some(e) = item.as_object() else {
            continue;
        };
        let mut entry = EducationEntry::new();
        entry.institution = field(e, "institution");
        entry.degree = {
            let study_type = field(e, "studyType");
            if study_type.is_empty() {
                field(e, "area")
            } else {
                study_type
            }
        };
        entry.location = field(e, "location");
        entry.start = field(e, "startDate");
        entry.end = field(e, "endDate");
        entry.details = field(e, "details");
        if !(entry.institution.is_empty()
            && entry.degree.is_empty()
            && entry.start.is_empty()
            && entry.end.is_empty()
            && entry.details.is_empty())
        {
            doc.education.push(entry);
        }
    }

    // skills
    for item in array(root, "skills") {
        let Some(s) = item.as_object() else {
            continue;
        };
        let group = SkillGroup {
            name: field(s, "name"),
            keywords: string_list(s.get("keywords")),
        };
        if !(group.name.is_empty() && group.keywords.is_empty()) {
            doc.skills.push(group);
        }
    }

    // certificates / certifications
    let cert_items = {
        let certificates = array(root, "certificates");
        if certificates.is_empty() {
            array(root, "certifications")
        } else {
            certificates
        }
    };
    for item in cert_items {
        let Some(c) = item.as_object() else {
            continue;
        };
        let cert = Certification {
            name: field(c, "name"),
            issuer: field(c, "issuer"),
            date: field(c, "date"),
            url: field(c, "url"),
        };
        if !(cert.name.is_empty()
            && cert.issuer.is_empty()
            && cert.date.is_empty()
            && cert.url.is_empty())
        {
            doc.certifications.push(cert);
        }
    }

    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::jsonresume::to_jsonresume;

    fn sample_value() -> Value {
        serde_json::json!({
            "$schema": "https://jsonresume.org/schema",
            "basics": {
                "name": "Alex Rivera",
                "label": "Developer",
                "email": "alex@example.com",
                "phone": "555-0100",
                "url": "alex.example",
                "summary": "Builds small tools.",
                "location": { "address": "Erie, PA" },
                "profiles": [
                    { "network": "GitHub", "username": "alexr", "url": "github.com/alexr" }
                ]
            },
            "work": [
                {
                    "name": "Example Works",
                    "position": "Developer",
                    "location": "Remote",
                    "startDate": "2021-03",
                    "summary": "Builds tools.",
                    "highlights": ["Did a thing."]
                },
                {
                    "name": "Old Mill",
                    "position": "Intern",
                    "startDate": "2020",
                    "endDate": "2021"
                }
            ],
            "education": [
                {
                    "institution": "Example College",
                    "studyType": "Associate degree",
                    "startDate": "2017",
                    "endDate": "2019"
                }
            ],
            "skills": [
                { "name": "Languages", "keywords": ["Rust", "SQL"] }
            ],
            "projects": [
                {
                    "name": "Widget",
                    "description": "A small widget.",
                    "highlights": ["Handled forms."],
                    "keywords": ["Rust"],
                    "url": "widget.example"
                }
            ],
            "certificates": [
                { "name": "First Aid", "issuer": "Red Cross", "date": "2020" }
            ]
        })
    }

    #[test]
    fn imports_basics_and_sections() {
        let doc = from_jsonresume(&sample_value()).unwrap();
        assert_eq!(doc.format_version, crate::model::FORMAT_VERSION);
        assert!(!doc.id.is_empty());
        assert_eq!(doc.title, "Alex Rivera");
        assert_eq!(doc.basics.name, "Alex Rivera");
        assert_eq!(doc.basics.headline, "Developer");
        assert_eq!(doc.basics.email, "alex@example.com");
        assert_eq!(doc.basics.location, "Erie, PA");
        assert_eq!(doc.basics.profiles[0].network, "GitHub");
        assert_eq!(doc.summary, "Builds small tools.");
        assert_eq!(doc.experience.len(), 2);
        assert_eq!(doc.experience[0].company, "Example Works");
        assert!(doc.experience[0].is_current);
        assert_eq!(doc.experience[0].start, "2021-03");
        assert_eq!(doc.experience[0].bullets, vec!["Did a thing.".to_string()]);
        assert!(!doc.experience[1].is_current);
        assert_eq!(doc.experience[1].end, "2021");
        assert_eq!(doc.education[0].degree, "Associate degree");
        assert_eq!(doc.skills[0].keywords, vec!["Rust".to_string(), "SQL".to_string()]);
        assert_eq!(doc.projects[0].tech, vec!["Rust".to_string()]);
        assert_eq!(doc.certifications[0].issuer, "Red Cross");
    }

    #[test]
    fn accepts_location_string_and_legacy_company_keys() {
        let value = serde_json::json!({
            "basics": { "name": "Sam Example", "location": "Erie, PA" },
            "work": [{ "company": "Example Co", "role": "Tester", "startDate": "2022", "endDate": "present" }]
        });
        let doc = from_jsonresume(&value).unwrap();
        assert_eq!(doc.basics.location, "Erie, PA");
        assert_eq!(doc.experience[0].company, "Example Co");
        assert_eq!(doc.experience[0].role, "Tester");
        assert!(doc.experience[0].is_current);
        assert_eq!(doc.experience[0].end, "present");
    }

    #[test]
    fn export_then_import_round_trips_core_content() {
        let original = from_jsonresume(&sample_value()).unwrap();
        let exported = to_jsonresume(&original);
        let back = from_jsonresume(&exported).unwrap();

        assert_eq!(back.basics, original.basics);
        assert_eq!(back.summary, original.summary);
        assert_eq!(back.skills, original.skills);
        assert_eq!(back.experience.len(), original.experience.len());
        for (a, b) in back.experience.iter().zip(original.experience.iter()) {
            assert_eq!(a.company, b.company);
            assert_eq!(a.role, b.role);
            assert_eq!(a.location, b.location);
            assert_eq!(a.start, b.start);
            assert_eq!(a.end, b.end);
            assert_eq!(a.is_current, b.is_current);
            assert_eq!(a.summary, b.summary);
            assert_eq!(a.bullets, b.bullets);
        }
        assert_eq!(back.education.len(), original.education.len());
        assert_eq!(back.education[0].institution, original.education[0].institution);
        assert_eq!(back.education[0].degree, original.education[0].degree);
        assert_eq!(back.projects[0].tech, original.projects[0].tech);
        assert_eq!(back.certifications, original.certifications);
    }

    #[test]
    fn non_object_is_an_error() {
        let err = from_jsonresume(&serde_json::json!([1, 2, 3])).unwrap_err();
        assert!(err.to_string().contains("JSON object"));
    }

    #[test]
    fn empty_object_gives_an_empty_named_document() {
        let doc = from_jsonresume(&serde_json::json!({})).unwrap();
        assert_eq!(doc.title, "Imported resume");
        assert_eq!(doc.format_version, crate::model::FORMAT_VERSION);
        assert!(doc.experience.is_empty());
    }
}
