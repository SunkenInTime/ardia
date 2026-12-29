(declare-datatype Page (Awake Frozen Discarded Unloaded))
(declare-datatype Candidate ((tab (id Int) (page Page) (seen Bool) (stamp Int))))
(define-fun awake ((x Candidate)) Bool (= (page x) Awake))
(define-fun opened ((x Candidate)) Bool (distinct (page x) Unloaded))

(define-fun preferred ((a Candidate) (b Candidate)) Candidate
  (ite (distinct (awake a) (awake b)) (ite (awake a) a b)
  (ite (distinct (opened a) (opened b)) (ite (opened a) a b)
  (ite (not (seen b)) a
  (ite (not (seen a)) b
  (ite (> (stamp a) (stamp b)) a b))))))

(define-fun step ((best Candidate) (next Candidate)) Candidate
  (ite (or
    (and (awake next) (not (awake best)))
    (and (= (awake next) (awake best))
      (or (and (opened next) (not (opened best)))
          (and (= (opened next) (opened best)) (seen next)
            (or (not (seen best)) (>= (stamp next) (stamp best)))))))
    next best))

(declare-const a Candidate)
(declare-const b Candidate)
(declare-const c Candidate)
(assert (or
  (distinct (step a b) (preferred a b))
  (distinct (step (step a b) c) (step a (step b c)))))
(check-sat)
