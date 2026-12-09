// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `chrome.alarms` (EE25): alarms with no timers and no threads. The shell calls
//! [`AlarmScheduler::tick`] with the current time, and gets back what fired.
//!
//! Behaviour per Chrome's `chrome.alarms` reference (<https://developer.chrome.com/docs/extensions/reference/api/alarms>):
//! `when` or `delayInMinutes` (exactly one), `periodInMinutes` at least 0.5 (Chrome clamps
//! shorter periods instead of refusing them in release builds; Mercury refuses, which is the
//! conservative reading), and a one-shot alarm disappears when it fires.

use std::collections::{BTreeMap, VecDeque};

use super::dispatch::{ApiResponse, ExtensionContext, field, get_object, get_opt_str};
use super::limits::Limits;
use super::request::{ApiError, ValidatedCall};
use super::schema::Value;

/// The shortest repeating period Chrome allows (30 seconds).
pub const MIN_PERIOD_MINUTES: f64 = 0.5;

/// One alarm.
#[derive(Debug, Clone, PartialEq)]
pub struct Alarm {
    /// Its name (`""` for an unnamed one).
    pub name: String,
    /// When it fires next, in unix ms.
    pub scheduled_time: i64,
    /// How often it repeats, in minutes.
    pub period_in_minutes: Option<f64>,
}

impl Alarm {
    /// The JSON of Chrome's `Alarm`.
    pub fn to_value(&self) -> Value {
        let mut o = BTreeMap::new();
        o.insert("name".to_owned(), Value::Str(self.name.clone()));
        o.insert(
            "scheduledTime".to_owned(),
            Value::Double(self.scheduled_time as f64),
        );
        if let Some(period) = self.period_in_minutes {
            o.insert("periodInMinutes".to_owned(), Value::Double(period));
        }
        Value::Object(o)
    }
}

/// The alarms of one extension.
#[derive(Debug, Clone)]
pub struct AlarmScheduler {
    /// The pending alarms, by name.
    pub alarms: BTreeMap<String, Alarm>,
    /// The time of the last operation, in unix ms.
    pub now: i64,
    /// Alarms that fired and were not delivered yet.
    pub fired: VecDeque<Alarm>,
    /// The caps.
    pub limits: Limits,
}

impl AlarmScheduler {
    /// An empty scheduler at `now`.
    pub fn new(now: i64, limits: Limits) -> AlarmScheduler {
        AlarmScheduler {
            alarms: BTreeMap::new(),
            now,
            fired: VecDeque::new(),
            limits,
        }
    }

    /// `alarms.create`: `when` or `delayInMinutes`, exactly one, and an optional period.
    pub fn create(
        &mut self,
        name: Option<String>,
        info: &BTreeMap<String, Value>,
    ) -> Result<Alarm, ApiError> {
        let name = name.unwrap_or_default();
        if name.len() > self.limits.max_alarm_name_bytes {
            return Err(ApiError::TooLarge {
                what: "an alarm name",
                limit: self.limits.max_alarm_name_bytes,
            });
        }
        let when = match field(info, "when") {
            Some(Value::Double(d)) => Some(*d),
            Some(Value::Int(i)) => Some(*i as f64),
            Some(_) => {
                return Err(ApiError::BadRequest {
                    message: "when must be a number",
                });
            }
            None => None,
        };
        let delay = match field(info, "delayInMinutes") {
            Some(Value::Double(d)) => Some(*d),
            Some(Value::Int(i)) => Some(*i as f64),
            Some(_) => {
                return Err(ApiError::BadRequest {
                    message: "delayInMinutes must be a number",
                });
            }
            None => None,
        };
        let period = match field(info, "periodInMinutes") {
            Some(Value::Double(d)) => Some(*d),
            Some(Value::Int(i)) => Some(*i as f64),
            Some(_) => {
                return Err(ApiError::BadRequest {
                    message: "periodInMinutes must be a number",
                });
            }
            None => None,
        };
        let scheduled_time = match (when, delay) {
            (Some(when), None) => {
                if !when.is_finite() {
                    return Err(ApiError::BadRequest {
                        message: "when must be finite",
                    });
                }
                when as i64
            }
            (None, Some(delay)) => {
                if !delay.is_finite() || delay < 0.0 {
                    return Err(ApiError::BadRequest {
                        message: "delayInMinutes must be positive",
                    });
                }
                self.now.saturating_add((delay * 60_000.0) as i64)
            }
            _ => {
                return Err(ApiError::BadRequest {
                    message: "give exactly one of when and delayInMinutes",
                });
            }
        };
        if let Some(period) = period
            && (!period.is_finite() || period < MIN_PERIOD_MINUTES)
        {
            return Err(ApiError::BadRequest {
                message: "periodInMinutes must be at least 0.5",
            });
        }
        let alarm = Alarm {
            name: name.clone(),
            scheduled_time,
            period_in_minutes: period,
        };
        if !self.alarms.contains_key(&name) && self.alarms.len() >= self.limits.max_alarms {
            return Err(ApiError::TooMany {
                what: "alarms",
                limit: self.limits.max_alarms,
            });
        }
        self.alarms.insert(name, alarm.clone());
        Ok(alarm)
    }

    /// `alarms.get`.
    pub fn get(&self, name: &str) -> Option<&Alarm> {
        self.alarms.get(name)
    }

    /// `alarms.getAll`.
    pub fn get_all(&self) -> Vec<&Alarm> {
        self.alarms.values().collect()
    }

    /// `alarms.clear`: whether one was removed.
    pub fn clear(&mut self, name: &str) -> bool {
        self.alarms.remove(name).is_some()
    }

    /// `alarms.clearAll`: how many were removed.
    pub fn clear_all(&mut self) -> usize {
        let n = self.alarms.len();
        self.alarms.clear();
        n
    }

    /// Moves time forward and returns the alarms that fired, rescheduling the repeating ones.
    ///
    /// A repeating alarm that was missed several times is rescheduled to its next future time
    /// instead of firing once per missed period (Chrome coalesces them too), and the loop is
    /// bounded so a tiny period cannot spin.
    pub fn tick(&mut self, now: i64) -> Vec<Alarm> {
        self.now = now;
        let mut fired = Vec::new();
        for alarm in self.alarms.values_mut() {
            if alarm.scheduled_time > now {
                continue;
            }
            let mut due = alarm.clone();
            due.scheduled_time = alarm.scheduled_time;
            fired.push(due);
            if let Some(period) = alarm.period_in_minutes {
                let period_ms = (period * 60_000.0).max(1.0) as i64;
                let mut next = alarm.scheduled_time;
                let mut steps = 0;
                while next <= now && steps < 10_000 {
                    next = next.saturating_add(period_ms);
                    steps += 1;
                }
                if next <= now {
                    next = now.saturating_add(period_ms);
                }
                alarm.scheduled_time = next;
            }
        }
        for alarm in fired.iter().cloned() {
            if alarm.period_in_minutes.is_none() {
                self.alarms.remove(&alarm.name);
            }
            self.fired.push_back(alarm);
        }
        fired
    }

    /// Drains the alarms that fired.
    pub fn take_fired(&mut self) -> Vec<Alarm> {
        self.fired.drain(..).collect()
    }
}

/// Handles one validated `alarms` call.
pub fn dispatch_alarms(
    state: &mut AlarmScheduler,
    _ctx: &ExtensionContext,
    call: &ValidatedCall,
) -> ApiResponse {
    match dispatch_alarms_inner(state, call) {
        Ok(response) => response,
        Err(error) => ApiResponse::Error(error),
    }
}

fn dispatch_alarms_inner(
    state: &mut AlarmScheduler,
    call: &ValidatedCall,
) -> Result<ApiResponse, ApiError> {
    if call.event().is_some() {
        return Ok(ApiResponse::EventAdded(true));
    }
    let response = match call.member {
        "create" => {
            let name = get_opt_str(&call.args, 0, "name")?;
            let info = get_object(&call.args, 1, "alarmInfo")?;
            let alarm = state.create(name, &info)?;
            ApiResponse::Ok(alarm.to_value())
        }
        "get" => {
            let name = get_opt_str(&call.args, 0, "name")?.unwrap_or_default();
            match state.get(&name) {
                Some(alarm) => ApiResponse::Ok(alarm.to_value()),
                None => ApiResponse::Ok(Value::Null),
            }
        }
        "getAll" => ApiResponse::Ok(Value::List(
            state.get_all().into_iter().map(Alarm::to_value).collect(),
        )),
        "clear" => {
            let name = get_opt_str(&call.args, 0, "name")?.unwrap_or_default();
            ApiResponse::Ok(Value::Bool(state.clear(&name)))
        }
        "clearAll" => ApiResponse::Ok(Value::Bool(state.clear_all() > 0)),
        _ => {
            return Err(ApiError::Unsupported {
                namespace: "alarms",
                member: call.member,
            });
        }
    };
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::dispatch::InstallType;
    use crate::api::registry::ApiRegistry;
    use crate::api::request::{ApiRequest, validate};
    use crate::id::ExtensionId;
    use crate::manifest::{Manifest, ManifestLimits};

    fn ctx() -> ExtensionContext {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        let manifest = Manifest::parse(
            br#"{"manifest_version":3,"name":"T","version":"1","permissions":["alarms"]}"#,
            &ManifestLimits::default(),
        )
        .unwrap();
        ExtensionContext::new(id, manifest, InstallType::Normal).unwrap()
    }

    fn scheduler() -> AlarmScheduler {
        AlarmScheduler::new(1_000_000, Limits::default())
    }

    fn info(pairs: &[(&str, Value)]) -> BTreeMap<String, Value> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    }

    fn call(s: &mut AlarmScheduler, member: &str, args: Vec<Value>) -> ApiResponse {
        let request = ApiRequest::call("alarms", member, args);
        let validated =
            validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).unwrap();
        dispatch_alarms(s, &ctx(), &validated)
    }

    #[test]
    fn create_with_delay_schedules_from_now() {
        let mut s = scheduler();
        let alarm = s
            .create(
                Some("a".into()),
                &info(&[("delayInMinutes", Value::Double(1.0))]),
            )
            .unwrap();
        assert_eq!(alarm.scheduled_time, 1_000_000 + 60_000);
        assert_eq!(s.get("a").unwrap().period_in_minutes, None);
    }

    #[test]
    fn create_with_when_uses_the_absolute_time() {
        let mut s = scheduler();
        let alarm = s
            .create(None, &info(&[("when", Value::Double(2_000_000.0))]))
            .unwrap();
        assert_eq!(alarm.name, "");
        assert_eq!(alarm.scheduled_time, 2_000_000);
    }

    #[test]
    fn create_refuses_both_or_neither_of_when_and_delay() {
        let mut s = scheduler();
        assert!(
            s.create(
                None,
                &info(&[
                    ("when", Value::Double(1.0)),
                    ("delayInMinutes", Value::Double(1.0))
                ])
            )
            .is_err()
        );
        assert!(s.create(None, &info(&[])).is_err());
    }

    #[test]
    fn create_refuses_a_too_short_period_and_a_bad_name() {
        let mut s = scheduler();
        assert!(
            s.create(
                None,
                &info(&[
                    ("delayInMinutes", Value::Double(1.0)),
                    ("periodInMinutes", Value::Double(0.4))
                ])
            )
            .is_err()
        );
        assert!(
            s.create(
                None,
                &info(&[
                    ("delayInMinutes", Value::Double(1.0)),
                    ("periodInMinutes", Value::Double(f64::NAN))
                ])
            )
            .is_err()
        );
        s.limits.max_alarm_name_bytes = 2;
        assert!(
            s.create(
                Some("long".into()),
                &info(&[("delayInMinutes", Value::Double(1.0))])
            )
            .is_err()
        );
        let ok = s.create(
            Some("ab".into()),
            &info(&[("delayInMinutes", Value::Double(1.0))]),
        );
        assert!(ok.is_ok());
    }

    #[test]
    fn the_alarm_cap_is_enforced_but_replacing_is_allowed() {
        let mut s = scheduler();
        s.limits.max_alarms = 1;
        s.create(
            Some("a".into()),
            &info(&[("delayInMinutes", Value::Double(1.0))]),
        )
        .unwrap();
        s.create(
            Some("a".into()),
            &info(&[("delayInMinutes", Value::Double(2.0))]),
        )
        .unwrap();
        assert!(
            s.create(
                Some("b".into()),
                &info(&[("delayInMinutes", Value::Double(1.0))])
            )
            .is_err()
        );
    }

    #[test]
    fn get_get_all_clear_and_clear_all() {
        let mut s = scheduler();
        s.create(
            Some("a".into()),
            &info(&[("delayInMinutes", Value::Double(1.0))]),
        )
        .unwrap();
        s.create(
            Some("b".into()),
            &info(&[("delayInMinutes", Value::Double(2.0))]),
        )
        .unwrap();
        assert!(s.get("a").is_some());
        assert_eq!(s.get_all().len(), 2);
        assert!(s.clear("a"));
        assert!(!s.clear("a"));
        assert_eq!(s.clear_all(), 1);
        assert_eq!(s.clear_all(), 0);
    }

    #[test]
    fn tick_fires_only_due_alarms_and_drops_one_shots() {
        let mut s = scheduler();
        s.create(
            Some("soon".into()),
            &info(&[("delayInMinutes", Value::Double(1.0))]),
        )
        .unwrap();
        s.create(
            Some("later".into()),
            &info(&[("delayInMinutes", Value::Double(10.0))]),
        )
        .unwrap();
        let fired = s.tick(1_000_000 + 60_000);
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].name, "soon");
        assert!(s.get("soon").is_none());
        assert!(s.get("later").is_some());
        assert_eq!(s.take_fired().len(), 1);
    }

    #[test]
    fn a_repeating_alarm_reschedules_and_coalesces_missed_periods() {
        let mut s = scheduler();
        s.create(
            Some("p".into()),
            &info(&[
                ("delayInMinutes", Value::Double(1.0)),
                ("periodInMinutes", Value::Double(1.0)),
            ]),
        )
        .unwrap();
        // Ten periods have passed at once.
        let fired = s.tick(1_000_000 + 600_000);
        assert_eq!(fired.len(), 1);
        let alarm = s.get("p").unwrap();
        assert!(alarm.scheduled_time > 1_000_000 + 600_000);
        assert_eq!(alarm.period_in_minutes, Some(1.0));
    }

    #[test]
    fn tick_before_the_time_fires_nothing() {
        let mut s = scheduler();
        s.create(None, &info(&[("delayInMinutes", Value::Double(1.0))]))
            .unwrap();
        assert!(s.tick(1_000_001).is_empty());
    }

    #[test]
    fn the_alarm_value_has_chromes_fields() {
        let mut s = scheduler();
        let alarm = s
            .create(
                Some("a".into()),
                &info(&[
                    ("delayInMinutes", Value::Double(1.0)),
                    ("periodInMinutes", Value::Double(2.0)),
                ]),
            )
            .unwrap();
        let Value::Object(o) = alarm.to_value() else {
            panic!("object")
        };
        assert_eq!(o.get("name"), Some(&Value::Str("a".into())));
        assert!(o.contains_key("scheduledTime"));
        assert_eq!(o.get("periodInMinutes"), Some(&Value::Double(2.0)));
    }

    #[test]
    fn the_handlers_reach_the_model() {
        let mut s = scheduler();
        assert!(
            !call(
                &mut s,
                "create",
                vec![
                    Value::Str("a".into()),
                    Value::Object(info(&[("delayInMinutes", Value::Double(1.0))]))
                ]
            )
            .is_error()
        );
        assert!(!call(&mut s, "get", vec![Value::Str("a".into())]).is_error());
        assert!(!call(&mut s, "getAll", vec![]).is_error());
        assert_eq!(
            call(&mut s, "clear", vec![Value::Str("a".into())]),
            ApiResponse::Ok(Value::Bool(true))
        );
        assert_eq!(
            call(&mut s, "clearAll", vec![]),
            ApiResponse::Ok(Value::Bool(false))
        );
        // get of an unknown alarm is null, not an error.
        assert_eq!(
            call(&mut s, "get", vec![Value::Str("nope".into())]),
            ApiResponse::Ok(Value::Null)
        );
    }
}
