//! The weekly look back: what a person keeping your books would bring up on a
//! Sunday evening, gathered into one message instead of a ping for each.
//!
//! # What it is for
//!
//! Some things in a vault are wrong by standing still, and nothing that runs on
//! a timer says so in a way anybody can act on:
//!
//! * A task a month late is announced every single day, and a reminder heard
//!   thirty times is not heard. Somebody who kept your diary would stop saying
//!   "it is late" and ask instead: *is it still wanted, put off, or stuck?*
//! * A project still "active" five months past its date.
//! * A loan with no date to be paid back by. The reminders only fire on a due
//!   date, so a debt without one is never mentioned again — 808,000 đ lent in
//!   June, never asked about.
//! * A pet's yearly vaccination, which nobody wrote down because the field
//!   says when it was given, not when it is due.
//! * QuickCaps kept for "later" that nobody went back to.
//!
//! # How
//!
//! Arithmetic on the vault, as `notice` is and for the same reason: if only a
//! model could tell it, it is not certain enough to interrupt somebody for.
//! Each thing found is one line with a question in it. Once a week — Sunday,
//! from 19:00 — the lines go out together, to the app and to the phone, where
//! the message is written into the chat's conversation so the replies ("bỏ
//! biển số đi", "MDP trả rồi") are read as answers by `syn::upkeep`.
//!
//! Each line carries a key, said at most once in `notice::SAID_FOR_DAYS`: a
//! week without an answer does not bring the same question back next Sunday.
//! At most `MOST` lines, the most pressing first. Nothing to ask is nothing
//! sent.

use chrono::{Datelike, NaiveDate};

/// How many lines one week's message may carry.
pub const MOST: usize = 6;

/// How late a task must be before it is asked about rather than announced.
pub const LATE_FOR_DAYS: i64 = 14;

/// How long a debt with no date to repay by may sit before it is asked about.
pub const DEBT_QUIET_DAYS: i64 = 60;

/// How many QuickCaps older than a week make a pile worth mentioning.
pub const QUICKCAP_PILE: usize = 5;

/// The hour on Sunday the week's message goes out, local time.
pub const HOUR: u32 = 19;

/// One thing worth asking about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    /// Said once in thirty days under this key.
    pub key: String,
    pub vi: String,
    pub en: String,
    /// Higher first.
    weight: u8,
}

/// A node as the look back reads it.
#[derive(Debug, Clone)]
pub struct Seen {
    pub id: String,
    pub node_type: String,
    pub title: String,
    pub properties: serde_json::Value,
    pub created_at: String,
}

fn text<'a>(v: &'a serde_json::Value, k: &str) -> &'a str {
    v.get(k).and_then(serde_json::Value::as_str).unwrap_or("").trim()
}

fn date(raw: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(raw.get(..10)?, "%Y-%m-%d").ok()
}

fn dmy(d: NaiveDate) -> String {
    d.format("%d/%m/%Y").to_string()
}

fn money(amount: f64) -> String {
    let digits = (amount.round() as i64).abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Everything worth asking about, most pressing first, before anything is
/// left out for having been said.
pub fn asks(nodes: &[Seen], today: NaiveDate) -> Vec<Ask> {
    let mut out = Vec::new();
    let mut piled: Vec<NaiveDate> = Vec::new();

    for n in nodes {
        let p = &n.properties;
        match n.node_type.as_str() {
            "task" => {
                if matches!(text(p, "status"), "done" | "canceled") {
                    continue;
                }
                let Some(due) = date(text(p, "due_date")) else { continue };
                let late = (today - due).num_days();
                if late >= LATE_FOR_DAYS {
                    out.push(Ask {
                        key: format!("syn-ask:late:{}", n.id),
                        vi: format!("“{}” trễ {late} ngày (hạn {}). Còn cần không — dời, chia nhỏ, hay bỏ?", n.title, dmy(due)),
                        en: format!("“{}” is {late} days late (due {}). Still wanted — move it, break it up, or drop it?", n.title, dmy(due)),
                        weight: 5,
                    });
                }
            }
            "project" => {
                if matches!(text(p, "status").to_lowercase().as_str(), "done" | "completed" | "archived" | "canceled" | "cancelled") {
                    continue;
                }
                let Some(due) = date(text(p, "due_date")) else { continue };
                if (today - due).num_days() > 7 {
                    out.push(Ask {
                        key: format!("syn-ask:project:{}", n.id),
                        vi: format!("Dự án “{}” hạn {} mà vẫn đang chạy. Đã xong chưa, hay hạn mới là khi nào?", n.title, dmy(due)),
                        en: format!("Project “{}” was due {} and is still open. Finished, or what is the new date?", n.title, dmy(due)),
                        weight: 4,
                    });
                }
            }
            "finance_debts" => {
                for d in p.get("debts").and_then(serde_json::Value::as_array).into_iter().flatten() {
                    if text(d, "status") == "completed" || !text(d, "dueDate").is_empty() {
                        continue;
                    }
                    let owed = d.get("totalAmount").and_then(serde_json::Value::as_f64).unwrap_or(0.0)
                        - d.get("paidAmount").and_then(serde_json::Value::as_f64).unwrap_or(0.0);
                    let Some(since) = date(text(d, "startDate")) else { continue };
                    if owed <= 0.0 || (today - since).num_days() < DEBT_QUIET_DAYS {
                        continue;
                    }
                    let who = text(d, "person");
                    let lent = text(d, "type") == "lend";
                    out.push(Ask {
                        key: format!("syn-ask:debt:{}", text(d, "id")),
                        vi: if lent {
                            format!("{who} còn nợ bạn {} từ {}, không có hạn trả. Nhắc họ, hay họ trả rồi?", money(owed), dmy(since))
                        } else {
                            format!("Bạn còn nợ {who} {} từ {}, không có hạn trả. Đã trả chưa?", money(owed), dmy(since))
                        },
                        en: if lent {
                            format!("{who} still owes you {} since {}, with no date to repay. Chase it, or was it paid?", money(owed), dmy(since))
                        } else {
                            format!("You still owe {who} {} since {}, with no date to repay. Paid yet?", money(owed), dmy(since))
                        },
                        weight: 3,
                    });
                }
            }
            "quickcap" => {
                if let Some(made) = date(&n.created_at) {
                    if (today - made).num_days() > 7 {
                        piled.push(made);
                    }
                }
            }
            _ => {}
        }

        // A yearly shot, on whatever kind the person keeps animals as: any
        // field that says when one was vaccinated.
        if let Some(obj) = p.as_object() {
            for (k, v) in obj {
                let k = k.to_lowercase();
                if !(k.contains("vaccinat") || k.contains("tiêm")) {
                    continue;
                }
                let Some(given) = v.as_str().and_then(date) else { continue };
                let Some(next) = given.with_year(given.year() + 1) else { continue };
                let until = (next - today).num_days();
                if (-30..=30).contains(&until) {
                    out.push(Ask {
                        key: format!("syn-ask:shot:{}:{}", n.id, next.year()),
                        vi: format!("{} tiêm phòng lần cuối {}: tới hạn tiêm nhắc khoảng {}. Đặt lịch chưa?", n.title, dmy(given), dmy(next)),
                        en: format!("{} was last vaccinated {}: the yearly shot is due around {}. Booked?", n.title, dmy(given), dmy(next)),
                        weight: 4,
                    });
                }
            }
        }
    }

    if piled.len() >= QUICKCAP_PILE {
        let oldest = piled.iter().min().copied().unwrap_or(today);
        out.push(Ask {
            key: format!("syn-ask:quickcap:{}", today.format("%Y-%m")),
            vi: format!("{} QuickCap chưa xếp, cũ nhất từ {}. Muốn mình gợi ý chỗ để cho từng cái không?", piled.len(), dmy(oldest)),
            en: format!("{} QuickCaps not filed yet, the oldest from {}. Want a suggestion for where each goes?", piled.len(), dmy(oldest)),
            weight: 1,
        });
    }

    out.sort_by(|a, b| b.weight.cmp(&a.weight).then_with(|| a.key.cmp(&b.key)));
    out
}

/// The nodes the look back reads, minus anything behind a lock.
pub fn seen(db: &crate::db::DbBridge) -> Vec<Seen> {
    let hidden = crate::syn::locks::Hidden::now(db);
    let rows = db.conn().prepare(
        "SELECT id, node_type, title, properties, created_at FROM nodes \
         WHERE node_type IN ('task', 'project', 'finance_debts', 'quickcap') \
            OR properties LIKE '%vaccinat%' OR properties LIKE '%tiêm%'",
    );
    let rows = rows.and_then(|mut stmt| {
        stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                row.get::<_, Option<String>>(4)?.unwrap_or_default(),
            ))
        })?
        .collect::<Result<Vec<_>, _>>()
    });
    match rows {
        Ok(rows) => rows
            .into_iter()
            .filter(|(id, kind, ..)| !hidden.hides(None, id, Some(kind)))
            .map(|(id, node_type, title, props, created_at)| Seen {
                id,
                node_type,
                title: title.split_whitespace().collect::<Vec<_>>().join(" "),
                properties: serde_json::from_str(&props).unwrap_or_default(),
                created_at,
            })
            .collect(),
        Err(e) => {
            log::warn!("[Syn Review] Could not read the vault: {e}");
            Vec::new()
        }
    }
}

/// This week's key, once the look back is due: Sunday from `HOUR`. `None`
/// any other time.
pub fn due(now: chrono::NaiveDateTime) -> Option<String> {
    use chrono::Timelike;
    (now.weekday() == chrono::Weekday::Sun && now.hour() >= HOUR).then(|| {
        let week = now.date().iso_week();
        format!("syn-weekly:{}-W{:02}", week.year(), week.week())
    })
}

/// The week's message: `(heading, lines)`, in the computer's language.
pub fn message(asks: &[Ask], vietnamese: bool) -> (String, Vec<String>) {
    let heading = if vietnamese { "Nhìn lại tuần này" } else { "Looking back on the week" };
    let mut lines: Vec<String> = asks.iter().map(|a| if vietnamese { a.vi.clone() } else { a.en.clone() }).collect();
    lines.push(
        if vietnamese {
            "Trả lời từng ý ngay đây cũng được, kiểu “biển số bỏ đi”, “MDP trả rồi”."
        } else {
            "Answer any of them right here — “drop the first one”, “MDP paid”."
        }
        .to_string(),
    );
    (heading.to_string(), lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn node(id: &str, kind: &str, title: &str, props: serde_json::Value) -> Seen {
        Seen { id: id.into(), node_type: kind.into(), title: title.into(), properties: props, created_at: "2026-11-01T00:00:00Z".into() }
    }

    /// The vault as it stood on 2026-12-02.
    fn this_vault() -> Vec<Seen> {
        let mut v = vec![
            node("Tasks/bien-so.md", "task", "Đăng ký biển số xe máy", json!({ "status": "todo", "due_date": "2026-10-31" })),
            node("Tasks/roadmap.md", "task", "Lên lộ trình điều chỉnh title", json!({ "status": "todo", "due_date": "2026-11-25" })),
            node("Tasks/done.md", "task", "Mua điện thoại cho bố", json!({ "status": "done", "due_date": "2026-10-01" })),
            node("Projects/s.md", "project", "Synabit 1.0", json!({ "status": "active", "due_date": "2026-07-09" })),
            node("Finance/Debts.json", "finance_debts", "Debts", json!({ "debts": [
                { "id": "d1", "type": "lend", "person": "MDP", "totalAmount": 808000, "paidAmount": 0, "startDate": "2026-06-05T16:17:56.000Z", "status": "active" },
                { "id": "d2", "type": "lend", "person": "Lan", "totalAmount": 100000, "paidAmount": 0, "startDate": "2026-06-05", "dueDate": "2026-12-30", "status": "active" }
            ]})),
            node("Things/cho-vang.md", "animal", "Chó Vàng", json!({ "species": "chó", "vaccinated_at": "2025-12-20" })),
            node("Things/meo.md", "animal", "Mèo Mun", json!({ "vaccinated_at": "2026-08-01" })),
        ];
        for i in 0..6 {
            v.push(node(&format!("QuickCaps/{i}.md"), "quickcap", "q", json!({})));
        }
        v
    }

    #[test]
    fn what_a_bookkeeper_would_bring_up() {
        let found = asks(&this_vault(), day("2026-12-02"));
        let keys: Vec<&str> = found.iter().map(|a| a.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "syn-ask:late:Tasks/bien-so.md",
                "syn-ask:project:Projects/s.md",
                "syn-ask:shot:Things/cho-vang.md:2026",
                "syn-ask:debt:d1",
                "syn-ask:quickcap:2026-12",
            ],
            "a task late a week, a debt with a date and a shot months away are not asked about"
        );
        assert_eq!(found[0].vi, "“Đăng ký biển số xe máy” trễ 32 ngày (hạn 31/10/2026). Còn cần không — dời, chia nhỏ, hay bỏ?");
        assert!(found[3].vi.starts_with("MDP còn nợ bạn 808.000 từ 05/06/2026"), "{}", found[3].vi);
    }

    #[test]
    fn a_few_quickcaps_are_not_a_pile() {
        let few: Vec<Seen> = (0..3).map(|i| node(&format!("{i}"), "quickcap", "q", json!({}))).collect();
        assert!(asks(&few, day("2026-12-02")).is_empty());
    }

    #[test]
    fn sunday_evening_once_a_week() {
        let at = |s: &str| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        assert_eq!(due(at("2026-12-06 19:00")).as_deref(), Some("syn-weekly:2026-W49"));
        assert_eq!(due(at("2026-12-06 22:30")).as_deref(), Some("syn-weekly:2026-W49"), "later that evening still, if the computer was off at seven");
        assert_eq!(due(at("2026-12-06 18:59")), None);
        assert_eq!(due(at("2026-12-07 19:00")), None);
    }

    #[test]
    fn the_message_ends_in_how_to_answer() {
        let (heading, lines) = message(&asks(&this_vault(), day("2026-12-02")), true);
        assert_eq!(heading, "Nhìn lại tuần này");
        assert!(lines.last().unwrap().contains("MDP trả rồi"));
    }
}
