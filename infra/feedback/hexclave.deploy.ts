import { SEAWEEDFS_4_51, SERVICES } from "../shared";

export const deploymentGroupId = "feedback";

export const deploy = () => ({
  services: {
    [SERVICES.feedbackObjects]: {
      type: "server",
      minInstances: 1,
      memory: "1GB",
      ports: { 8888: { protocol: "tcp" } },
      image: SEAWEEDFS_4_51,
      startCommand:
        "mkdir -p /data/weed && cd /data/weed && " +
        "exec weed server -dir=/data/weed -filer -master.volumePreallocate=false -master.volumeSizeLimitMB=512 -volume.max=18",
      persistentVolumes: { reports: { path: "/data", sizeGb: 10 } },
      env: {},
    },
  },
});
