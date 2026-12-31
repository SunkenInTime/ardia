import { serve } from "srvx";
import { createApp } from "./app.ts";
import { createAuth } from "./auth.ts";
import { ConfigError, readConfig } from "./config.ts";
import { createPool, migrate } from "./db.ts";
import { webhookSender } from "./mail.ts";
import { PostgresRepository } from "./postgres.ts";

async function main(): Promise<void> {
  const config = readConfig(process.env);
  const pool = createPool(config.databaseUrl, config.poolSize);
  if (config.migrateOnStart) {
    const applied = await migrate(pool);
    if (applied.length) console.log(`[vault] applied migrations: ${applied.join(", ")}`);
  }
  const repo = new PostgresRepository(pool);
  const auth = createAuth({
    database: pool,
    secret: config.secret,
    baseURL: config.baseURL,
    trustedOrigins: config.allowedOrigins,
    rateLimit: true,
    rateLimitStorage: "database",
    signIns: repo,
    sendVerificationEmail: config.verificationWebhook ? webhookSender(config.verificationWebhook, config.verificationWebhookToken) : undefined,
  });
  const { fetch } = createApp({ auth, repo, secret: config.secret, baseURL: config.baseURL, allowedOrigins: config.allowedOrigins, clientIpHeader: config.clientIpHeader, requireEmailVerification: config.requireEmailVerification });
  const server = serve({ fetch, port: config.port, hostname: config.host, silent: true, gracefulShutdown: false });
  await server.ready();
  console.log(`[vault] listening on ${config.host}:${config.port}`);
  let stopping = false;
  const stop = async () => {
    if (stopping) return;
    stopping = true;
    await server.close();
    await pool.end();
    process.exit(0);
  };
  process.on("SIGTERM", stop);
  process.on("SIGINT", stop);
}

process.on("unhandledRejection", (reason) => {
  console.error("[vault] unhandled rejection:", reason instanceof Error ? reason.name : "unknown");
});

main().catch((error: unknown) => {
  console.error(error instanceof ConfigError ? `[vault] ${error.message}` : `[vault] failed to start: ${error instanceof Error ? error.message : "unknown error"}`);
  process.exit(1);
});
