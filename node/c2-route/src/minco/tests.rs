use super::*;

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol * (1.0 + a.abs().max(b.abs()))
}

#[test]
fn one_piece_rest_to_rest_is_the_minimum_jerk_quintic() {
    let mut m = Minco::new(3, &[[0.0; 3]], &[[1.0, 2.0, -1.0]]);
    m.set(&[], &[1.0]);
    // p(t) = p1 (10 t³ - 15 t⁴ + 6 t⁵).
    let c = m.coefficients();
    let want = [0.0, 0.0, 0.0, 10.0, -15.0, 6.0];
    for k in 0..6 {
        assert!(close(c[k][0], want[k], 1e-9), "k={k}: {} vs {}", c[k][0], want[k]);
        assert!(close(c[k][1], 2.0 * want[k], 1e-9));
    }
    // Its jerk energy: ∫ (60 - 360 t + 360 t²)² dt = 720 for a unit move.
    assert!(close(m.energy(), 720.0 * (1.0 + 4.0 + 1.0), 1e-9), "{}", m.energy());
}

#[test]
fn pieces_meet_their_waypoints_smoothly() {
    for s in [2, 3, 4] {
        let head = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        let tail = [[5.0, 1.0, 0.5], [1.0, 0.5, 0.0]];
        let q = [[1.0, 0.5, 0.1], [2.5, -0.5, 0.3], [4.0, 0.8, 0.2]];
        let t = [1.2, 0.7, 1.5, 0.9];
        let mut m = Minco::new(s, &head, &tail);
        m.set(&q, &t);
        let p0 = m.eval(0, 0.0, 0);
        assert!(p0.iter().all(|v| v.abs() < 1e-9));
        assert!(close(m.eval(0, 0.0, 1)[0], 1.0, 1e-9));
        let end = m.eval(3, t[3], 0);
        assert!(close(end[0], 5.0, 1e-9) && close(end[1], 1.0, 1e-9), "{end:?}");
        for i in 0..3 {
            let at = m.eval(i, t[i], 0);
            for d in 0..3 {
                assert!(close(at[d], q[i][d], 1e-9), "s={s} waypoint {i}: {at:?}");
            }
            // Continuous to derivative 2s - 2.
            for r in 0..=(2 * s - 2) {
                let a = m.eval(i, t[i], r);
                let b = m.eval(i + 1, 0.0, r);
                for d in 0..3 {
                    assert!(close(a[d], b[d], 1e-7), "s={s} join {i} derivative {r}: {a:?} vs {b:?}");
                }
            }
        }
    }
}

/// A cost through the coefficients: the effort, plus a sampled term on position and velocity.
fn cost(m: &Minco, gc: &mut [V3], gt: &mut [f64]) -> f64 {
    let n = m.n;
    let mut f = m.energy();
    m.add_energy_grad(1.0, gc, gt);
    let k = 8;
    let mut b0 = vec![0.0; n];
    let mut b1 = vec![0.0; n];
    for i in 0..m.pieces() {
        let ti = m.durations()[i];
        for j in 0..=k {
            let t = ti * j as f64 / k as f64;
            let w = if j == 0 || j == k { 0.5 } else { 1.0 } * ti / k as f64;
            basis(n, 0, t, &mut b0);
            basis(n, 1, t, &mut b1);
            let p = m.eval(i, t, 0);
            let v = m.eval(i, t, 1);
            let a = m.eval(i, t, 2);
            // h = sin(p.x) + 0.5 |v|², weighted by the time step.
            let h = p[0].sin() + 0.5 * dot(v, v);
            f += w * h;
            let gp = [p[0].cos(), 0.0, 0.0];
            let gv = v;
            for kk in 0..n {
                gc[n * i + kk] = add(gc[n * i + kk], gp, w * b0[kk]);
                gc[n * i + kk] = add(gc[n * i + kk], gv, w * b1[kk]);
            }
            gt[i] += h * w / ti + w * (dot(gp, v) + dot(gv, a)) * j as f64 / k as f64;
        }
    }
    f
}

#[test]
fn the_gradient_reaches_waypoints_and_durations() {
    for s in [3, 4] {
        let head = [[0.0, 0.0, 0.0], [1.0, 0.2, 0.0]];
        let tail = [[3.0, 1.0, 0.5], [1.0, 0.0, 0.0]];
        let q = vec![[1.0, 0.5, 0.1], [2.0, 0.2, 0.4]];
        let t = vec![1.1, 0.8, 1.3];
        let eval = |q: &[V3], t: &[f64]| -> (f64, Vec<V3>, Vec<f64>) {
            let mut m = Minco::new(s, &head, &tail);
            m.set(q, t);
            let mut gc = vec![[0.0; 3]; m.n * t.len()];
            let mut gt = vec![0.0; t.len()];
            let f = cost(&m, &mut gc, &mut gt);
            let mut gq = vec![[0.0; 3]; q.len()];
            m.propagate(&gc, &mut gt, &mut gq);
            (f, gq, gt)
        };
        let (_, gq, gt) = eval(&q, &t);
        let h = 1e-6;
        for i in 0..q.len() {
            for d in 0..3 {
                let mut qp = q.clone();
                qp[i][d] += h;
                let mut qm = q.clone();
                qm[i][d] -= h;
                let fd = (eval(&qp, &t).0 - eval(&qm, &t).0) / (2.0 * h);
                assert!(close(gq[i][d], fd, 1e-4), "s={s} q[{i}][{d}]: {} vs {fd}", gq[i][d]);
            }
        }
        for i in 0..t.len() {
            let mut tp = t.clone();
            tp[i] += h;
            let mut tm = t.clone();
            tm[i] -= h;
            let fd = (eval(&q, &tp).0 - eval(&q, &tm).0) / (2.0 * h);
            assert!(close(gt[i], fd, 1e-4), "s={s} T[{i}]: {} vs {fd}", gt[i]);
        }
    }
}

#[test]
fn durations_map_both_ways() {
    for t in [0.05, 0.5, 1.0, 1.7, 12.0] {
        assert!(close(duration(tau_of(t)), t, 1e-12), "{t}");
    }
    for tau in [-2.0, -0.3, 0.0, 0.4, 3.0] {
        let h = 1e-6;
        let fd = (duration(tau + h) - duration(tau - h)) / (2.0 * h);
        assert!(close(duration_grad(tau), fd, 1e-6), "{tau}");
    }
}

#[test]
fn lbfgs_finds_rosenbrocks_minimum() {
    let mut x = vec![-1.2, 1.0];
    let r = lbfgs(
        &mut x,
        |x, g| {
            let (a, b) = (x[0], x[1]);
            g[0] = -2.0 * (1.0 - a) - 400.0 * a * (b - a * a);
            g[1] = 200.0 * (b - a * a);
            (1.0 - a).powi(2) + 100.0 * (b - a * a).powi(2)
        },
        &Lbfgs { g_eps: 1e-10, delta: 0.0, max_iterations: 500, ..Default::default() },
    );
    assert!((x[0] - 1.0).abs() < 1e-5 && (x[1] - 1.0).abs() < 1e-5, "{x:?} {r:?}");
}

#[test]
fn space_and_time_together_balance_effort_against_time() {
    // A rest-to-rest move of 1 in one piece, effort plus ρ T: E = 720 / T⁵, so T* = (5 × 720 / ρ)^(1/6).
    let rho = 50.0;
    let mut x = vec![tau_of(3.0)];
    lbfgs(
        &mut x,
        |x, g| {
            let t = duration(x[0]);
            let mut m = Minco::new(3, &[[0.0; 3]], &[[1.0, 0.0, 0.0]]);
            m.set(&[], &[t]);
            let mut gc = vec![[0.0; 3]; 6];
            let mut gt = vec![rho];
            m.add_energy_grad(1.0, &mut gc, &mut gt);
            let mut gq = vec![];
            m.propagate(&gc, &mut gt, &mut gq);
            g[0] = gt[0] * duration_grad(x[0]);
            m.energy() + rho * t
        },
        &Lbfgs { g_eps: 1e-12, delta: 0.0, ..Default::default() },
    );
    let want = (5.0 * 720.0 / rho).powf(1.0 / 6.0);
    assert!(close(duration(x[0]), want, 1e-5), "{} vs {want}", duration(x[0]));
}
