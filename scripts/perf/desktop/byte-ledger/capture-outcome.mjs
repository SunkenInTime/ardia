export const rejectedExitCode = 75;
export const rejectionReasons = Object.freeze(["document-not-found", "document-not-loaded", "insufficient-traffic"]);

export class CaptureRejected extends Error {
  constructor(reason, message) {
    if (!rejectionReasons.includes(reason)) throw new TypeError(`Unknown capture rejection ${reason}`);
    super(message);
    this.name = "CaptureRejected";
    this.reason = reason;
  }
}

export const rejectionReport = (error) => `${JSON.stringify({ outcome: "rejected", reason: error.reason })}\n`;

export const parseRejection = (text) => rejectionReasons.find((reason) => text === rejectionReport({ reason })) ?? null;
