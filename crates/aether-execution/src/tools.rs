use crate::arithmetic::Expression;
use anyhow::{Context, Result, bail, ensure};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error, MapAccess, Visitor},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Contract {
    PlainText,
    Integer,
    Decimal,
    Boolean,
    SingleIdentifier,
    JsonObject,
    StructuredStatistics,
}
impl Contract {
    pub fn accepts(self, v: &Value) -> bool {
        match self {
            Self::PlainText => v.as_str().is_some_and(|s| !s.trim().is_empty()),
            Self::Integer => v.is_i64() || v.is_u64(),
            Self::Decimal => v.is_number(),
            Self::Boolean => v.is_boolean(),
            Self::SingleIdentifier => v.as_str().is_some_and(identifier),
            Self::JsonObject => v.is_object(),
            Self::StructuredStatistics => serde_json::from_value::<Summary>(v.clone()).is_ok(),
        }
    }
}
pub fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    Count,
    Sum,
    Minimum,
    Maximum,
    Mean,
    Median,
    PopulationVariance,
    SampleVariance,
    PopulationStdDev,
    SampleStdDev,
    All,
    MeanAndStdDev,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    pub count: usize,
    pub sum: f64,
    pub minimum: f64,
    pub maximum: f64,
    pub mean: f64,
    pub median: f64,
    pub population_variance: f64,
    pub sample_variance: Option<f64>,
    pub population_std_dev: f64,
    pub sample_std_dev: Option<f64>,
}
impl Summary {
    pub fn compute(input: &[f64]) -> Result<Self> {
        ensure!(
            !input.is_empty() && input.len() <= 65536,
            "invalid series size"
        );
        // Center before updating the running mean so small differences at
        // large offsets survive rounding. Use the median as a stable origin.
        let mut sorted = input.to_vec();
        sorted.sort_by(f64::total_cmp);
        let count = sorted.len();
        let median = sorted[(count - 1) / 2].midpoint(sorted[count / 2]);
        let (mut mean, mut m2, mut sum, mut correction) = (0., 0., 0f64, 0.);
        for (i, &x) in sorted.iter().enumerate() {
            ensure!(x.is_finite(), "non-finite value");
            let centered = x - median;
            let delta = centered - mean;
            mean += delta / (i + 1) as f64;
            m2 += delta * (centered - mean);
            let next = sum + x;
            correction += if sum.abs() >= x.abs() {
                (sum - next) + x
            } else {
                (x - next) + sum
            };
            sum = next;
        }
        sum += correction;
        ensure!(
            sum.is_finite() && mean.is_finite() && m2.is_finite() && m2 >= 0.,
            "statistics overflow"
        );
        let population_variance = m2 / count as f64;
        let sample_variance = (count > 1).then(|| m2 / (count - 1) as f64);
        Ok(Self {
            count,
            sum,
            minimum: sorted[0],
            maximum: sorted[count - 1],
            median,
            mean: sum / count as f64,
            population_variance,
            sample_variance,
            population_std_dev: population_variance.sqrt(),
            sample_std_dev: sample_variance.map(f64::sqrt),
        })
    }
    pub fn select(&self, m: Metric) -> Result<Value> {
        match m {
            Metric::All => Ok(json!(self)),
            Metric::MeanAndStdDev => {
                Ok(json!({"mean":self.mean,"population_std_dev":self.population_std_dev}))
            }
            _ => {
                let v = json!(self)[json!(m).as_str().unwrap()].take();
                ensure!(!v.is_null(), "sample statistic requires two observations");
                Ok(v)
            }
        }
    }
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Fields(pub BTreeMap<String, Value>);
impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Unique;
        impl<'de> Visitor<'de> for Unique {
            type Value = Fields;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a flat object with unique fields")
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Fields, A::Error> {
                let mut fields = Fields::default();
                while let Some((k, v)) = map.next_entry::<String, Value>()? {
                    fields.insert(k, v).map_err(A::Error::custom)?;
                }
                Ok(fields)
            }
        }
        d.deserialize_map(Unique)
    }
}
impl Fields {
    pub fn insert(&mut self, k: String, v: Value) -> Result<()> {
        ensure!(
            !k.trim().is_empty() && (v.is_number() || v.is_boolean() || v.is_string()),
            "invalid field or nested value"
        );
        ensure!(!self.0.contains_key(&k), "duplicate field");
        self.0.insert(k, v);
        Ok(())
    }
    fn select(&self, names: &[String]) -> Result<Value> {
        ensure!(!names.is_empty(), "empty selection");
        let mut out = Fields::default();
        for name in names {
            out.insert(
                name.clone(),
                self.0.get(name).context("missing field")?.clone(),
            )?;
        }
        Ok(json!(out))
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Tool {
    Arithmetic {
        expression: String,
    },
    Statistics {
        values: Vec<f64>,
        metric: Metric,
    },
    Extract {
        fields: Fields,
        field: String,
    },
    Select {
        fields: Fields,
        fields_to_keep: Vec<String>,
    },
    Construct {
        fields: Fields,
    },
    Lookup {
        entries: Fields,
        key: String,
    },
    Table {
        rows: Vec<Fields>,
        key_field: String,
        key: Value,
        value_field: String,
    },
}
#[derive(Clone, Debug)]
pub enum Prepared {
    Arithmetic(Expression),
    Statistics(Vec<f64>, Metric),
    Fields(Tool, usize),
}
impl Prepared {
    pub fn cost(&self) -> usize {
        match self {
            Self::Arithmetic(e) => e.cost(),
            Self::Statistics(v, _) => v.len(),
            Self::Fields(_, n) => *n,
        }
    }
    pub fn execute(&self) -> Result<Value> {
        match self {
            Self::Arithmetic(e) => e.evaluate(),
            Self::Statistics(v, m) => Summary::compute(v)?.select(*m),
            Self::Fields(t, _) => t.run_fields(),
        }
    }
}
impl Tool {
    fn run_fields(&self) -> Result<Value> {
        match self {
            Self::Extract { fields, field } => {
                Ok(fields.0.get(field).context("missing field")?.clone())
            }
            Self::Select {
                fields,
                fields_to_keep,
            } => fields.select(fields_to_keep),
            Self::Construct { fields } => Ok(json!(fields)),
            Self::Lookup { entries, key } => Ok(entries.0.get(key).context("missing key")?.clone()),
            Self::Table {
                rows,
                key_field,
                key,
                value_field,
            } => rows
                .iter()
                .find(|row| row.0.get(key_field) == Some(key))
                .and_then(|row| row.0.get(value_field))
                .cloned()
                .context("missing cell"),
            _ => bail!("not a structured operation"),
        }
    }
    pub fn prepare(&self) -> Result<(Prepared, Contract)> {
        let (v, n) = match self {
            Self::Arithmetic { expression } => {
                return Ok((
                    Prepared::Arithmetic(Expression::parse(expression)?),
                    Contract::Decimal,
                ));
            }
            Self::Statistics { values, metric } => {
                ensure!(
                    !values.is_empty() && values.iter().all(|x| x.is_finite()),
                    "invalid series"
                );
                let c = match metric {
                    Metric::All => Contract::StructuredStatistics,
                    Metric::MeanAndStdDev => Contract::JsonObject,
                    Metric::Count => Contract::Integer,
                    _ => Contract::Decimal,
                };
                return Ok((Prepared::Statistics(values.clone(), *metric), c));
            }
            Self::Extract { fields, field } => (
                fields.0.get(field).context("missing field")?,
                fields.0.len(),
            ),
            Self::Select {
                fields,
                fields_to_keep,
            } => {
                let mut seen = HashSet::new();
                ensure!(
                    !fields_to_keep.is_empty()
                        && fields_to_keep
                            .iter()
                            .all(|k| fields.0.contains_key(k) && seen.insert(k)),
                    "missing or duplicate selection"
                );
                return Ok((
                    Prepared::Fields(self.clone(), fields.0.len() + fields_to_keep.len()),
                    Contract::JsonObject,
                ));
            }
            Self::Construct { fields } => {
                ensure!(!fields.0.is_empty(), "empty object");
                return Ok((
                    Prepared::Fields(self.clone(), fields.0.len()),
                    Contract::JsonObject,
                ));
            }
            Self::Lookup { entries, key } => {
                (entries.0.get(key).context("missing key")?, entries.0.len())
            }
            Self::Table {
                rows,
                key_field,
                key,
                value_field,
            } => {
                ensure!(
                    key.is_string() || key.is_i64() || key.is_u64(),
                    "invalid lookup key"
                );
                let mut seen = HashSet::new();
                let mut result = None;
                for row in rows {
                    ensure!(
                        row.0.keys().eq(rows[0].0.keys()),
                        "inconsistent table schema"
                    );
                    let id = row.0.get(key_field).context("missing key column")?;
                    ensure!(
                        (id.is_string() && key.is_string())
                            || ((id.is_i64() || id.is_u64()) && !key.is_string()),
                        "inconsistent key type"
                    );
                    ensure!(seen.insert(id.to_string()), "duplicate lookup key");
                    let v = row.0.get(value_field).context("missing value column")?;
                    if id == key {
                        result = Some(v)
                    }
                }
                (
                    result.context("missing key")?,
                    rows.iter().map(|r| r.0.len()).sum(),
                )
            }
        };
        let contract = match &v {
            Value::String(_) => Contract::PlainText,
            Value::Bool(_) => Contract::Boolean,
            Value::Object(_) => Contract::JsonObject,
            Value::Number(n) if n.is_f64() => Contract::Decimal,
            Value::Number(_) => Contract::Integer,
            _ => bail!("unsupported value"),
        };
        Ok((Prepared::Fields(self.clone(), n), contract))
    }
}
