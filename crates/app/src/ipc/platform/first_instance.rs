pub(in crate::ipc) fn claim_first_instance<T>(
    mut create: impl FnMut() -> std::io::Result<T>,
    mut exists: impl FnMut() -> bool,
) -> std::io::Result<T> {
    const FIRST_INSTANCE_TRIES: usize = 3;
    let mut refused = None;
    for _ in 0..FIRST_INSTANCE_TRIES {
        match create() {
            Ok(made) => return Ok(made),
            Err(problem) if problem.kind() == std::io::ErrorKind::PermissionDenied => {
                if exists() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::AddrInUse,
                        "another Ardia is serving this control pipe",
                    ));
                }
                refused = Some(problem);
            }
            Err(problem) => return Err(problem),
        }
    }
    Err(refused.unwrap_or_else(|| std::io::Error::other("the control pipe couldn't be created")))
}

#[cfg(test)]
mod first_instance_tests {
    use std::io;

    fn denied() -> io::Error {
        io::Error::from(io::ErrorKind::PermissionDenied)
    }

    #[test]
    fn a_pipe_held_by_another_server_is_a_retryable_conflict() {
        let made: io::Result<()> = super::claim_first_instance(|| Err(denied()), || true);
        assert_eq!(made.unwrap_err().kind(), io::ErrorKind::AddrInUse);
    }

    #[test]
    fn a_pipe_freed_between_the_create_and_the_check_is_claimed_on_the_next_try() {
        let mut tries = 0;
        let made = super::claim_first_instance(
            || {
                tries += 1;
                if tries == 1 { Err(denied()) } else { Ok(tries) }
            },
            || false,
        );
        assert_eq!(made.unwrap(), 2);
    }

    #[test]
    fn a_persistent_permission_problem_without_a_pipe_stays_final() {
        let mut tries = 0;
        let made: io::Result<()> = super::claim_first_instance(
            || {
                tries += 1;
                Err(denied())
            },
            || false,
        );
        assert_eq!(made.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(tries, 3);
        let other: io::Result<()> =
            super::claim_first_instance(|| Err(io::Error::from(io::ErrorKind::NotFound)), || true);
        assert_eq!(other.unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn a_name_whose_only_instance_is_taken_is_a_conflict_on_the_first_try() {
        let mut tries = 0;
        let made: io::Result<()> = super::claim_first_instance(
            || {
                tries += 1;
                Err(io::Error::from(io::ErrorKind::AddrInUse))
            },
            || false,
        );
        assert_eq!(made.unwrap_err().kind(), io::ErrorKind::AddrInUse);
        assert_eq!(tries, 1);
    }
}
