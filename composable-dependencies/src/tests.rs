use super::*;

#[test]
fn a_dependency_is_visible_inside_its_scope() {
    with_dependency(true, || {
        let dependency = Dependency::<bool>::get();

        assert!(dependency.is_some());
        assert!(!dependency.is_none());
        assert!(*dependency.unwrap()); // == true
    });
}

#[test]
fn a_dependency_does_not_outlive_its_scope() {
    with_dependency(true, || {});
    assert!(Dependency::<bool>::get().is_none());
}

#[test]
fn a_nested_scope_overrides_then_restores() {
    with_dependency(1u32, || {
        assert_eq!(*Dependency::<u32>::get().unwrap(), 1);

        with_dependency(2u32, || {
            assert_eq!(*Dependency::<u32>::get().unwrap(), 2);
        });

        assert_eq!(*Dependency::<u32>::get().unwrap(), 1);
    });
}

#[test]
fn distinct_types_coexist_in_one_scope() {
    with_dependencies((1u32, "…"), || {
        assert_eq!(*Dependency::<u32>::get().unwrap(), 1);
        assert_eq!(*Dependency::<&str>::get().unwrap(), "…");
    });
}

#[test]
fn get_or_default_needs_no_registration_for_copy_types() {
    assert_eq!(Dependency::<u32>::get_or_default(), 0);
}

#[test]
#[should_panic(expected = "was not registered")]
fn default_dependency_panics_rather_than_constructing_itself_in_a_test() {
    #[derive(Default)]
    struct Counted;

    impl DependencyDefault for Counted {}

    let dependency = Dependency::<Counted>::get();
    assert!(dependency.is_none());

    let _: &Counted = &dependency; // `Deref` is available because `DependencyDefault`
}

#[test]
fn dependencies_are_thread_scoped() {
    with_dependency(1u32, || {
        let on_another_thread = std::thread::spawn(|| Dependency::<u32>::get().is_none());

        assert!(on_another_thread.join().unwrap());
        assert_eq!(*Dependency::<u32>::get().unwrap(), 1);
    });
}
