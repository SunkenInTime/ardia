import { post, message } from "ardia/worker/self";
import { chunks } from "./sink";

message.on((data: unknown) => {
  const text = typeof data === "string" ? data : JSON.stringify(data);
  const parts = chunks(text, 3);
  parts.forEach((part, index) => post({ part, index, done: index === parts.length - 1 }));
  if (parts.length === 0) post({ part: "", index: 0, done: true });
});
