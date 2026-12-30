use super::*;
type Matrix = Vec<Vec<f64>>;
fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scale {
    pub mean: Features,
    pub sd: Features,
    pub constant: [bool; N],
    pub min: Features,
    pub max: Features,
}
impl Scale {
    pub fn fit(rows: &[Features]) -> Result<Self> {
        ensure!(!rows.is_empty(), "empty training data");
        let mut s = Self {
            mean: [0.; N],
            sd: [0.; N],
            constant: [false; N],
            min: rows[0],
            max: rows[0],
        };
        for (k, row) in rows.iter().enumerate() {
            for (j, &x) in row.iter().enumerate() {
                ensure!(x.is_finite() && x.abs() < 1e12, "invalid feature");
                s.min[j] = s.min[j].min(x);
                s.max[j] = s.max[j].max(x);
                let d = x - s.mean[j];
                s.mean[j] += d / (k + 1) as f64;
                s.sd[j] += d * (x - s.mean[j]);
            }
        }
        for j in 0..N {
            s.sd[j] = (s.sd[j] / rows.len() as f64).sqrt();
            s.constant[j] = s.sd[j] <= 1e-10;
        }
        Ok(s)
    }
    pub fn transform(&self, row: &Features, n: usize) -> Result<Vec<f64>> {
        ensure!(
            (1..=N).contains(&n) && row.iter().all(|x| x.is_finite()),
            "invalid feature vector"
        );
        let mut v = vec![1.];
        for (j, x) in row.iter().take(n).enumerate() {
            let z = if self.constant[j] {
                0.
            } else {
                (x - self.mean[j]) / self.sd[j]
            };
            ensure!(z.is_finite() && z.abs() < 1e12, "invalid normalization");
            v.push(z)
        }
        Ok(v)
    }
}
#[derive(Debug, Clone)]
struct System {
    a: Matrix,
    b: Vec<f64>,
    count: usize,
}
impl System {
    fn new(n: usize, lambda: f64) -> Result<Self> {
        ensure!(
            (1..=N + 1).contains(&n) && lambda.is_finite() && lambda > 0.,
            "invalid dimension or regularization"
        );
        let mut a = vec![vec![0.; n]; n];
        for (i, row) in a.iter_mut().enumerate() {
            row[i] = lambda
        }
        Ok(Self {
            a,
            b: vec![0.; n],
            count: 0,
        })
    }
    fn update(&mut self, x: &[f64], y: f64) -> Result<()> {
        ensure!(
            x.len() == self.b.len() && x.iter().all(|v| v.abs() < 1e12) && (0.0..=1.0).contains(&y),
            "invalid observation"
        );
        for (i, &v) in x.iter().enumerate() {
            self.b[i] += v * y;
            for (j, &w) in x.iter().enumerate() {
                self.a[i][j] += v * w
            }
        }
        self.count += 1;
        Ok(())
    }
    fn solve(&self) -> Result<Head> {
        let n = self.b.len();
        let mut l = vec![vec![0.; n]; n];
        for i in 0..n {
            for j in 0..=i {
                let d = self.a[i][j] - dot(&l[i][..j], &l[j][..j]);
                ensure!(
                    d.is_finite() && (i != j || d > 0.),
                    "Cholesky factorization failed"
                );
                l[i][j] = if i == j { d.sqrt() } else { d / l[j][j] };
            }
        }
        let mut beta = forward(&l, &self.b);
        for i in (0..n).rev() {
            beta[i] = (beta[i] - (i + 1..n).map(|j| l[j][i] * beta[j]).sum::<f64>()) / l[i][i];
        }
        ensure!(beta.iter().all(|x| x.is_finite()), "unstable fit");
        Ok(Head {
            l,
            beta,
            count: self.count,
        })
    }
}
fn forward(l: &Matrix, x: &[f64]) -> Vec<f64> {
    let mut z = Vec::with_capacity(x.len());
    for (i, &v) in x.iter().enumerate() {
        z.push((v - dot(&l[i][..i], &z)) / l[i][i])
    }
    z
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Head {
    pub l: Matrix,
    pub beta: Vec<f64>,
    pub count: usize,
}
impl Head {
    fn uncertainty(&self, x: &[f64]) -> f64 {
        let z = forward(&self.l, x);
        dot(&z, &z).sqrt()
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ridge {
    pub scale: Scale,
    pub width: usize,
    pub lambda: f64,
    pub heads: [Head; 7],
}
pub struct Observation {
    pub x: Features,
    pub rewards: [Option<f64>; 7],
}
#[derive(Debug, Serialize, Clone, Copy, PartialEq)]
pub enum Fallback {
    NoEligible,
    LowMargin,
    OutsideDomain,
    LowSupport,
}
#[derive(Debug, Serialize)]
pub struct Decision {
    pub initial: Option<Action>,
    pub selected: Option<Action>,
    pub scores: [Option<f64>; 7],
    pub eligible: Mask,
    pub best: Option<f64>,
    pub runner_up: Option<f64>,
    pub margin: Option<f64>,
    pub leverage: Option<f64>,
    pub fallback: Option<Fallback>,
    pub normalize_ns: u128,
    pub predict_ns: u128,
    pub uncertainty_ns: u128,
    pub select_ns: u128,
}
impl Ridge {
    pub fn fit(rows: &[Observation], width: usize, lambda: f64) -> Result<Self> {
        ensure!((1..=N).contains(&width), "invalid feature count");
        let scale = Scale::fit(&rows.iter().map(|r| r.x).collect::<Vec<_>>())?;
        let mut systems = vec![System::new(width + 1, lambda)?; 7];
        for row in rows {
            let x = scale.transform(&row.x, width)?;
            for (s, y) in systems.iter_mut().zip(row.rewards) {
                if let Some(v) = y {
                    s.update(&x, v)?
                }
            }
        }
        let heads = systems
            .iter()
            .map(System::solve)
            .collect::<Result<Vec<_>>>()?
            .try_into()
            .unwrap();
        let model = Self {
            scale,
            width,
            lambda,
            heads,
        };
        model.validate()?;
        Ok(model)
    }
    pub fn validate(&self) -> Result<()> {
        let n = self.width;
        ensure!(
            (1..=N).contains(&n) && self.lambda.is_finite() && self.lambda > 0.,
            "invalid ridge"
        );
        for i in 0..N {
            let s = &self.scale;
            ensure!(
                [s.mean[i], s.sd[i], s.min[i], s.max[i]]
                    .iter()
                    .all(|v| v.is_finite())
                    && s.min[i] <= s.mean[i]
                    && s.mean[i] <= s.max[i]
                    && s.sd[i] >= 0.
                    && s.constant[i] == (s.sd[i] <= 1e-10),
                "invalid scale"
            )
        }
        for h in &self.heads {
            ensure!(
                h.beta.len() == n + 1
                    && h.l.len() == n + 1
                    && h.beta.iter().all(|v| v.abs() < 1e12)
                    && h.l.iter().enumerate().all(|(i, r)| r.len() == n + 1
                        && r[i] > 0.
                        && r.iter()
                            .enumerate()
                            .all(|(j, v)| v.abs() < 1e24 && (j <= i || *v == 0.))),
                "invalid coefficients or factor"
            );
        }
        Ok(())
    }
    pub fn decide(
        &self,
        row: &Features,
        eligible: Mask,
        threshold: Option<f64>,
    ) -> Result<Decision> {
        let t = Instant::now();
        let x = self.scale.transform(row, self.width)?;
        let normalize_ns = t.elapsed().as_nanos();
        let t = Instant::now();
        let scores = std::array::from_fn(|i| {
            (eligible[i] && self.heads[i].count > 0).then(|| dot(&self.heads[i].beta, &x))
        });
        ensure!(
            scores.iter().flatten().all(|v| v.is_finite()),
            "invalid prediction"
        );
        let predict_ns = t.elapsed().as_nanos();
        let t = Instant::now();
        let mut order = (0..7).filter(|&i| scores[i].is_some()).collect::<Vec<_>>();
        order.sort_by(|&a, &b| scores[b].partial_cmp(&scores[a]).unwrap());
        let first = order.first().copied();
        let best = first.and_then(|i| scores[i]);
        let runner_up = order.get(1).and_then(|&i| scores[i]);
        let margin = best.zip(runner_up).map(|(a, b)| a - b);
        let initial = first.map(|i| ACTIONS[i]);
        let fallback = if !eligible.contains(&true) {
            Some(Fallback::NoEligible)
        } else if first.is_none_or(|i| self.heads[i].count < 5 && threshold.is_some()) {
            Some(Fallback::LowSupport)
        } else if threshold.is_some()
            && row[..self.width]
                .iter()
                .enumerate()
                .any(|(i, &v)| v < self.scale.min[i] || v > self.scale.max[i])
        {
            Some(Fallback::OutsideDomain)
        } else if margin.zip(threshold).is_some_and(|(m, t)| m < t) {
            Some(Fallback::LowMargin)
        } else {
            None
        };
        let selected = if fallback.is_some() {
            [6, 0, 1, 2, 3, 4, 5]
                .into_iter()
                .find(|&i| eligible[i])
                .map(|i| ACTIONS[i])
        } else {
            initial
        };
        let select_ns = t.elapsed().as_nanos();
        let t = Instant::now();
        let leverage = first.map(|i| self.heads[i].uncertainty(&x));
        ensure!(leverage.is_none_or(f64::is_finite), "unstable leverage");
        Ok(Decision {
            initial,
            selected,
            eligible,
            scores,
            best,
            runner_up,
            margin,
            leverage,
            fallback,
            normalize_ns,
            predict_ns,
            select_ns,
            uncertainty_ns: t.elapsed().as_nanos(),
        })
    }
}

pub struct Bandit {
    state: Vec<System>,
    alpha: f64,
    seed: u64,
}
pub fn random(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *seed;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}
impl Bandit {
    pub fn new(dim: usize, lambda: f64, alpha: f64, seed: u64) -> Result<Self> {
        ensure!(alpha.is_finite() && alpha >= 0., "invalid exploration");
        Ok(Self {
            state: vec![System::new(dim, lambda)?; 7],
            alpha,
            seed,
        })
    }
    /// Only the selected feedback is visible. The caller owns the oracle.
    pub fn step(
        &mut self,
        x: &[f64],
        mask: Mask,
        feedback: impl FnOnce(Action) -> f64,
    ) -> Result<(Action, f64, bool)> {
        ensure!(
            x.len() == self.state[0].b.len() && x.iter().all(|v| v.abs() < 1e12),
            "invalid context"
        );
        let mut greedy = f64::NEG_INFINITY;
        let mut values = vec![];
        for (i, st) in self.state.iter().enumerate() {
            if mask[i] {
                let h = st.solve()?;
                let pred = dot(x, &h.beta);
                greedy = greedy.max(pred);
                let score = pred + self.alpha * h.uncertainty(x);
                ensure!(score.is_finite(), "nonfinite UCB");
                values.push((score, random(&mut self.seed), i, pred));
            }
        }
        let (_, _, i, pred) = values
            .into_iter()
            .max_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .context("no eligible arm")?;
        let y = feedback(ACTIONS[i]);
        self.state[i].update(x, y)?;
        Ok((ACTIONS[i], y, pred < greedy))
    }
}
#[cfg(test)]
#[test]
fn partial_feedback() {
    let mut b = Bandit::new(2, 1., 0.5, 42).unwrap();
    assert_eq!(b.state[0].solve().unwrap().uncertainty(&[3., 4.]), 5.);
    for _ in 0..100 {
        let result = b.step(
            &[1., 2.],
            [false, true, false, false, false, false, false],
            |a| {
                assert_eq!(a, Action::Top3);
                0.75
            },
        );
        assert!(result.is_ok());
    }
    assert_eq!(b.state[1].count, 100);
    assert_eq!(b.state[0].count, 0);
    assert_eq!(b.state[1].a[0][1], b.state[1].a[1][0]);
}
