import assert from "node:assert/strict";
import { globSync } from "node:fs";
import { registerHooks } from "node:module";
import { dirname } from "node:path";
import { test } from "node:test";

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith(".") && !/\.\w+$/.test(specifier)) return nextResolve(`${specifier}.ts`, context);
    return nextResolve(specifier, context);
  },
});

const infra = new URL("../../../../infra/", import.meta.url);
const groups = {};
const initialAllowFeedbackDeploy = process.env.ARDIA_ALLOW_FEEDBACK_GROUP_DEPLOY;
process.env.ARDIA_ALLOW_FEEDBACK_GROUP_DEPLOY = "1";
try {
  for (const file of globSync("*/hexclave.deploy.ts", { cwd: infra })) {
    const name = dirname(file);
    const referenced = [];
    const { deploy, deploymentGroupId } = await import(new URL(`${name}/hexclave.deploy.ts`, infra));
    const config = deploy({
      secret: (secret) => `secret:${secret}`,
      service: (service) => ({
        hostname: () => {
          referenced.push(service);
          return `host:${service}`;
        },
      }),
      hexclave: { projectId: "project", secretServerKey: "key" },
    });
    groups[name] = { deploymentGroupId, services: config.services, referenced, deploy };
  }
} finally {
  if (initialAllowFeedbackDeploy === undefined) delete process.env.ARDIA_ALLOW_FEEDBACK_GROUP_DEPLOY;
  else process.env.ARDIA_ALLOW_FEEDBACK_GROUP_DEPLOY = initialAllowFeedbackDeploy;
}

const envOf = (group, service) => groups[group].services[service].env;
const { SERVICES, SECRETS } = await import(new URL("shared.ts", infra));
const feedbackEnv = envOf("site", "site");

test("the site serves feedback and donations using the existing feedback store", () => {
  assert.equal(SERVICES.feedbackObjects, "ardia-feedback-objects");
  assert.equal(Object.hasOwn(groups.site.services, SERVICES.feedbackObjects), false);
  assert.equal(feedbackEnv.OBJECTS_HOST, `host:${SERVICES.feedbackObjects}`);
  assert.equal(feedbackEnv.COLLECTOR_HOST, feedbackEnv.TELEMETRY_COLLECTOR_HOST);
  assert.equal(feedbackEnv.FEEDBACK_UPLOAD_SECRET, `secret:${SECRETS.feedbackUploadSecret}`);
  assert.equal(feedbackEnv.DONATE_STRIPE_KEY, `secret:${SECRETS.donateStripeKey}`);
  assert.deepEqual(Object.keys(groups.site.services.site.ports), ["8080"]);
});

test("reports are stored on a service that replays are not written to", () => {
  const replayWriters = [envOf("site", "site").TELEMETRY_OBJECTS_HOST, envOf("dashboard", "dashboard").REPLAYS_HOST];
  for (const replayHost of replayWriters) {
    assert.notEqual(feedbackEnv.OBJECTS_HOST, replayHost, `reports and replays share one store (${replayHost})`);
  }
});

test("the report store keeps reports without expiry and cannot outgrow its disk", () => {
  assert.equal(groups.feedback.deploymentGroupId, "feedback");
  const store = groups.feedback.services[SERVICES.feedbackObjects];
  assert.ok(store, "the feedback deployment defines the report store");
  const volumes = Object.values(store.persistentVolumes);
  assert.equal(volumes.length, 1, "the report store has one volume");
  assert.ok(!/-ttl\b/.test(store.startCommand), "reports are kept with no expiry");
  const volumeMax = Number(/-volume\.max=(\d+)/.exec(store.startCommand)?.[1]);
  const volumeMb = Number(/-master\.volumeSizeLimitMB=(\d+)/.exec(store.startCommand)?.[1]);
  assert.ok(volumeMax > 0 && volumeMb > 0, "the volume count and size limit are set");
  assert.ok(volumeMax * volumeMb <= volumes[0].sizeGb * 1024, `${volumeMax} volumes of ${volumeMb} MB do not fit on ${volumes[0].sizeGb} GB`);
});

test("the dashboard reads attachments from the store the report server writes to", () => {
  assert.equal(envOf("dashboard", "dashboard").FEEDBACK_OBJECTS_HOST, feedbackEnv.OBJECTS_HOST);
});

test("each service has one owner and every reference resolves", () => {
  const defined = new Map();
  for (const [name, group] of Object.entries(groups)) {
    for (const service of Object.keys(group.services)) {
      assert.ok(!defined.has(service), `${service} is declared by both ${defined.get(service)} and ${name}`);
      defined.set(service, name);
    }
  }
  for (const [name, group] of Object.entries(groups)) {
    for (const service of group.referenced) assert.ok(defined.has(service), `${name} points at ${service}, which no group defines`);
  }
});

test("infra/feedback/hexclave.deploy.ts refuses deployment without explicit opt-in regardless of auth env", () => {
  const saved = {
    HEXCLAVE_SECRET_SERVER_KEY: process.env.HEXCLAVE_SECRET_SERVER_KEY,
    STACK_SECRET_SERVER_KEY: process.env.STACK_SECRET_SERVER_KEY,
    ARDIA_ALLOW_FEEDBACK_GROUP_DEPLOY: process.env.ARDIA_ALLOW_FEEDBACK_GROUP_DEPLOY,
  };
  try {
    delete process.env.ARDIA_ALLOW_FEEDBACK_GROUP_DEPLOY;
    delete process.env.HEXCLAVE_SECRET_SERVER_KEY;
    delete process.env.STACK_SECRET_SERVER_KEY;
    assert.throws(() => groups.feedback.deploy(), /ARDIA_ALLOW_FEEDBACK_GROUP_DEPLOY=1/);

    process.env.HEXCLAVE_SECRET_SERVER_KEY = "live-key";
    assert.throws(() => groups.feedback.deploy(), /ARDIA_ALLOW_FEEDBACK_GROUP_DEPLOY=1/);

    delete process.env.HEXCLAVE_SECRET_SERVER_KEY;
    process.env.STACK_SECRET_SERVER_KEY = "stack-key";
    assert.throws(() => groups.feedback.deploy(), /ARDIA_ALLOW_FEEDBACK_GROUP_DEPLOY=1/);

    process.env.ARDIA_ALLOW_FEEDBACK_GROUP_DEPLOY = "1";
    assert.ok(groups.feedback.deploy().services[SERVICES.feedbackObjects]);
  } finally {
    for (const [key, value] of Object.entries(saved)) {
      if (value === undefined) delete process.env[key];
      else process.env[key] = value;
    }
  }
});
