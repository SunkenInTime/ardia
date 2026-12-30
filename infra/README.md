# Infrastructure

Each subdirectory under `infra/` containing `hexclave.deploy.ts` corresponds to a Hexclave deployment group. Service IDs are project-wide unique in Hexclave and are verified across all groups by `apps/site/server/test/storage.test.mjs`.

## `infra/feedback/hexclave.deploy.ts`

- The live Hexclave deployment group `feedback` owns `ardia-feedback-objects` (the 10 GB SeaweedFS `reports` persistent volume storing Report a Problem attachments with no expiry) alongside the legacy `ardia-feedback` receiver container.
- `infra/site/hexclave.deploy.ts` connects to `ardia-feedback-objects` cross-group (`OBJECTS_HOST: service(SERVICES.feedbackObjects).hostname()`), matching `infra/dashboard/hexclave.deploy.ts`. Do **not** declare `ardia-feedback-objects` inside `infra/site/hexclave.deploy.ts` — Hexclave rejects duplicate service IDs with HTTP 409.
- `infra/feedback/hexclave.deploy.ts` intentionally lists only `ardia-feedback-objects`, has no `deploy.sh`, is not wired into `.github/workflows/deploy.yml`, and unconditionally refuses to run regardless of authentication method (`HEXCLAVE_SECRET_SERVER_KEY`, `STACK_SECRET_SERVER_KEY`, or `hexclave login` session) unless `ARDIA_ALLOW_FEEDBACK_GROUP_DEPLOY=1` is explicitly set. Deploying it would remove the legacy `ardia-feedback` receiver from the `feedback` group; do not run it until Ops and the owner explicitly approve retiring the old receiver.
