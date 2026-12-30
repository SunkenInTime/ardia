import { SECRETS, SERVICES } from "../shared";

export const deploymentGroupId = "site";

export const deploy = ({ secret, service }: any) => ({
  services: {
    site: {
      type: "serverless",
      public: true,
      ports: { 8080: { protocol: "http" } },
      dockerfilePath: "Dockerfile",
      minInstances: 1,
      maxInstances: 2,
      env: {
        TELEMETRY_COLLECTOR_HOST: service(SERVICES.collector).hostname(),
        TELEMETRY_CLICKHOUSE_HOST: service(SERVICES.clickhouse).hostname(),
        TELEMETRY_OBJECTS_HOST: service(SERVICES.objects).hostname(),
        TELEMETRY_REPLAYS_READ_TOKEN: secret(SECRETS.replaysReadToken),
        OBJECTS_HOST: service(SERVICES.feedbackObjects).hostname(),
        COLLECTOR_HOST: service(SERVICES.collector).hostname(),
        FEEDBACK_UPLOAD_SECRET: secret(SECRETS.feedbackUploadSecret),
        DONATE_STRIPE_KEY: secret(SECRETS.donateStripeKey),
        GITHUB_REPO: "ardia-browser/ardia",
        DASHBOARD_URL: "https://dash.ardia.dev",
        PUBLIC_URL: "https://ardia.dev",
        DOCS_HOST: service(SERVICES.docs).hostname(),
      },
    },
  },
});
