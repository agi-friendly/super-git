use super::*;
use std::{
    sync::{mpsc, Arc},
    thread,
    time::Duration,
};

#[test]
fn a_peer_or_restarted_window_cannot_own_the_previous_index() {
    let first = crate::session::View::default();
    let peer = crate::session::View::default();
    let key = first.begin().unwrap();
    let other = peer.begin().unwrap();
    let binding = Binding {
        owner: key.clone(),
        profile: "profile-one".into(),
        revision: 1,
    };
    binding.check(&key, "profile-one", 1).unwrap();
    assert!(binding.check(&other, "profile-one", 1).is_err());
    assert!(binding.check(&key, "profile-two", 1).is_err());
    assert!(binding.check(&key, "profile-one", 2).is_err());
    first.close();
    let reopened = first.begin().unwrap();
    assert!(binding.check(&reopened, "profile-one", 1).is_err());
    assert!(first.authorize(&key).is_err());
    assert!(peer.authorize(&other).is_ok());
}

#[test]
fn dropping_or_expiring_one_value_cannot_evict_another_opening() {
    struct Notice(mpsc::Sender<()>);
    impl Drop for Notice {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }
    let (tx, rx) = mpsc::channel();
    let newer = Expiring::new(Notice(tx.clone()), Instant::now() + TTL).unwrap();
    let old = Expiring::new(Notice(tx.clone()), Instant::now() + TTL).unwrap();
    drop(old);
    rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let expired = Expiring::new(Notice(tx), Instant::now()).unwrap();
    rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(expired.value.lock().unwrap().is_none());
    assert!(newer.value.lock().unwrap().is_some());
    drop(newer);
    rx.recv_timeout(Duration::from_secs(2)).unwrap();
}

#[test]
fn both_proofs_share_one_deadline_and_cancel_does_not_affect_a_peer() {
    let stop = AtomicBool::new(true);
    let peer = AtomicBool::new(false);
    assert!(bounded::<()>(&stop, Instant::now() + TTL, || panic!(
        "canceled before launch"
    ))
    .is_err());
    stop.store(false, Ordering::Release);
    assert!(bounded::<()>(&stop, Instant::now(), || panic!("expired before launch")).is_err());
    // Simulate cancellation while a response is in flight.
    assert!(bounded(&stop, Instant::now() + TTL, || {
        stop.store(true, Ordering::Release);
        Ok("late")
    })
    .is_err());
    assert_eq!(bounded(&peer, Instant::now() + TTL, || Ok(1)).unwrap(), 1);
    assert!(!peer.load(Ordering::Acquire));
}

#[test]
fn concurrent_cancellation_discards_the_late_result_and_releases_the_value() {
    let cancel = AtomicBool::new(false);
    let peer = AtomicBool::new(false);
    let (entered, ready) = mpsc::channel();
    let (resume, go) = mpsc::channel();
    let data = Expiring::new(vec![1u8; 1024], Instant::now() + TTL).unwrap();
    let weak = Arc::downgrade(&data.value);
    thread::scope(|scope| {
        let stop = &cancel;
        let job = scope.spawn(move || {
            bounded(stop, Instant::now() + TTL, || {
                entered.send(()).unwrap();
                go.recv_timeout(Duration::from_secs(3)).unwrap();
                Ok(data)
            })
        });
        ready.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(weak.upgrade().is_some());
        cancel.store(true, Ordering::Release);
        assert_eq!(bounded(&peer, Instant::now() + TTL, || Ok(42)).unwrap(), 42);
        resume.send(()).unwrap();
        assert!(job.join().unwrap().is_err());
    });
    assert!(weak.upgrade().is_none());
}
