(declare-datatype Event (Publish Enqueue Receive Take))
(declare-const event Event)
(declare-const pending Bool)
(declare-const sending Int)
(declare-const queued Int)
(declare-const receiving Int)

(define-fun valid ((batch Bool) (s Int) (q Int) (r Int)) Bool
  (and (>= s 0) (>= q 0) (>= r 0)
       (= (+ s q r) (ite batch 1 0))))

(define-fun allowed () Bool
  (or (= event Publish)
      (and (= event Enqueue) (> sending 0))
      (and (= event Receive) (> queued 0))
      (and (= event Take) (> receiving 0))))

(define-fun delta ((e Event)) Int (ite (= event e) 1 0))
(define-fun next-pending () Bool (or (= event Publish) (and pending (distinct event Take))))
(define-fun next-sending () Int
  (- (+ sending (ite pending 0 (delta Publish))) (delta Enqueue)))
(define-fun next-queued () Int (- (+ queued (delta Enqueue)) (delta Receive)))
(define-fun next-receiving () Int (- (+ receiving (delta Receive)) (delta Take)))

(assert (or (not (valid false 0 0 0))
            (and (valid pending sending queued receiving) allowed
                 (or (and (= event Take) (not pending))
                     (not (valid next-pending next-sending next-queued next-receiving))))))
(check-sat)
(reset)

(declare-datatype Batch ((batch (revision Int) (snapshot Int) (topics (_ BitVec 64)) (progress Bool))))
(define-fun merge ((a Batch) (b Batch)) Batch
  (batch (ite (>= (revision b) (revision a)) (revision b) (revision a))
         (ite (>= (revision b) (revision a)) (snapshot b) (snapshot a))
         (bvor (topics a) (topics b))
         (and (progress a) (progress b))))
(declare-const a Batch)
(declare-const b Batch)
(declare-const c Batch)
(define-fun winner () Batch
  (ite (and (>= (revision c) (revision a)) (>= (revision c) (revision b))) c
       (ite (>= (revision b) (revision a)) b a)))
(define-fun result () Batch (merge (merge a b) c))
(assert (or (distinct result (merge a (merge b c)))
            (distinct (revision result) (revision winner))
            (distinct (snapshot result) (snapshot winner))
            (distinct (progress result) (and (progress a) (progress b) (progress c)))
            (distinct (topics result) (bvor (topics a) (topics b) (topics c)))))
(check-sat)
