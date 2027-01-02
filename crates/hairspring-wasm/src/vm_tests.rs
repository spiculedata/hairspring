use super::*;

/// Another guest's watchdog moves the epoch shortly before this guest's time is over, and this guest's thread is held up between the
/// look at the time and the new deadline. Its own watchdog moves the epoch in that gap, which the new deadline then does not see.
#[test]
fn a_guest_is_stopped_although_the_epoch_moved_while_it_was_looking_at_the_time() {
    let wat = r#"(module (memory (export "memory") 1) (func (export "run") (result i32) (loop $l (br $l)) (i32.const 0)))"#;
    let module = CompiledModule::compile(wat.as_bytes()).unwrap();
    let config = VmConfig {
        fuel: 20_000_000_000, // some seconds: without a stop the guest ends by this, and the test fails and does not hang
        ..VmConfig::default()
    };
    let mut vm = module.instantiate(1, vec![], config).unwrap();
    let mut looks = 0;
    vm.store.epoch_deadline_callback(move |c| {
        let answer = when_the_epoch_moves(c.data());
        looks += 1;
        if looks == 1 {
            assert!(matches!(answer, UpdateDeadline::Continue(_)));
            std::thread::sleep(Duration::from_millis(600));
        }
        Ok(answer)
    });
    let other = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        module.engine.increment_epoch();
    });
    assert_eq!(
        vm.run_with_wall(Duration::from_millis(400)),
        RunResult::TimedOut
    );
    other.join().unwrap();
}
