use super::*;
fn observations() -> Vec<Observation> {
    (0..20)
        .map(|i| {
            let mut x = [3.; N];
            x[0] = i as f64;
            x[1] = x[0];
            Observation {
                x,
                rewards: [
                    Some(i as f64 / 20.),
                    Some(0.1),
                    None,
                    None,
                    None,
                    None,
                    None,
                ],
            }
        })
        .collect()
}
#[test]
fn scaling() {
    let mut a = [0.; N];
    a[0] = 2.;
    let s = Scale::fit(&[[0.; N], a]).unwrap();
    assert_eq!((s.mean[0], s.sd[0]), (1., 1.));
    a[0] = 5.;
    assert_eq!(s.transform(&a, 2).unwrap(), [1., 4., 0.]);
    a[1] = f64::NAN;
    assert!(Scale::fit(&[a]).is_err());
    assert!(s.transform(&a, 2).is_err());
}
#[test]
fn fit_and_mask() {
    let o = observations();
    assert!(Ridge::fit(&o, N, 0.).is_err());
    assert!(Ridge::fit(&[], 1, 1.).is_err());
    let m = Ridge::fit(&o, N, 1e-6).unwrap();
    let x = o[18].x;
    let d = m.decide(&x, [true; 7], None).unwrap();
    assert_eq!(d.selected, Some(Action::Top1));
    assert!((d.best.unwrap() - 0.9).abs() < 1e-6);
    assert_eq!(m.heads[2].count, 0);
    assert_eq!(m.decide(&x, [false; 7], None).unwrap().selected, None);
    assert_eq!(
        m.decide(&x, [false, true, true, true, true, true, true], None)
            .unwrap()
            .selected,
        Some(Action::Top3)
    );
    assert_eq!(
        m.decide(&x, [true; 7], Some(1.)).unwrap().fallback,
        Some(Fallback::LowMargin)
    );
    assert_eq!(
        m.decide(&[100.; N], [true; 7], Some(0.)).unwrap().selected,
        Some(Action::Adaptive)
    );
    let m = Ridge::fit(
        &[Observation {
            x,
            rewards: [Some(1.); 7],
        }],
        1,
        1.,
    )
    .unwrap();
    assert!((m.heads[0].beta[0] - 0.5).abs() < 1e-12);
    assert_eq!(
        m.decide(&x, [true; 7], None).unwrap().initial,
        Some(Action::Top1)
    );
}
#[test]
fn reward() {
    for (t, n, r) in [
        (Target::Facts, (0, 1, 0), 0.),
        (Target::Facts, (1, 1, 1), 0.95),
        (Target::Conflict, (1, 2, 1), 0.),
        (Target::Unsupported, (0, 0, 0), 1.),
    ] {
        let o = Outcome::new(t, n, 5, 10, true).unwrap();
        assert!((o.reward(Reward::default()) - r).abs() < 1e-8)
    }
    assert!(Outcome::new(Target::Facts, (1, 0, 1), 0, 0, false).is_err());
}
#[test]
fn artifact() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("model");
    let selector = fingerprint(&0);
    let mut a = Artifact::new(
        Ridge::fit(&observations(), N, 1.)?,
        selector.clone(),
        fingerprint(&1),
        fingerprint(&2),
        "revision".into(),
        0.,
    );
    a.save(&p)?;
    assert!(a.save(&p).is_err());
    let b = Artifact::load(&p, &selector)?;
    assert_eq!(a.ridge.heads[0].beta, b.ridge.heads[0].beta);
    assert!(Artifact::load(&p, "bad").is_err());
    let x = observations()[3].x;
    assert_eq!(
        a.ridge.decide(&x, [true; 7], None)?.best,
        b.ridge.decide(&x, [true; 7], None)?.best
    );
    a.version.clear();
    assert!(a.validate(&selector).is_err());
    a.version = b.version;
    a.schema.swap(0, 1);
    assert!(a.validate(&selector).is_err());
    a.schema.swap(0, 1);
    a.actions.swap(0, 1);
    assert!(a.validate(&selector).is_err());
    a.actions.swap(0, 1);
    a.ridge.heads[0].beta[0] = f64::INFINITY;
    assert!(a.validate(&selector).is_err());
    a.ridge.heads[0].beta.clear();
    assert!(a.validate(&selector).is_err());
    std::fs::write(&p, "{")?;
    assert!(Artifact::load(&p, &selector).is_err());
    File::create(&p)?.set_len(MAX + 1)?;
    assert!(Artifact::load(&p, &selector).is_err());
    Ok(())
}
#[test]
fn seeded_feedback_and_regret() -> Result<()> {
    let run = || -> Result<_> {
        let mut b = Bandit::new(2, 1., 0.5, 123)?;
        let mut history = vec![];
        let mut revealed = 0;
        let mut regret = 0.;
        for _ in 0..32 {
            let (choice, y, _) = b.step(&[1., 1.], [true; 7], |a| {
                revealed += 1;
                if a == Action::Top1 { 1. } else { 0.25 }
            })?;
            history.push(choice);
            regret += 1. - y;
        }
        assert_eq!(revealed, 32);
        assert_eq!(
            regret,
            history.iter().filter(|&&a| a != Action::Top1).count() as f64 * 0.75
        );
        Ok(history)
    };
    assert_eq!(run()?, run()?);
    Ok(())
}
#[test]
fn bounded_partial_credit() -> Result<()> {
    assert!(Outcome::new(Target::Facts, (1, 2, 1), 11, 10, false).is_err());
    assert_eq!(
        Outcome::new(Target::Facts, (1, 2, 1), 10, 10, false)?.reward(Reward::default()),
        0.225
    );
    assert_eq!(
        Outcome::new(Target::Unsupported, (0, 0, 2), 10, 10, false)?.reward(Reward::default()),
        0.
    );
    assert_eq!(
        Outcome::new(Target::Conflict, (2, 2, 2), 0, 10, true)?.reward(Reward::default()),
        1.
    );
    Ok(())
}
