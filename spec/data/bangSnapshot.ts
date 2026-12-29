const ASCII_ROW = /^[\x00-\x7f]*$/;
const LONE_SURROGATE = /[\uD800-\uDFFF]/gu;

export type BangSnapshot = { etag: string; generatedAt: string; ascii: string; unicode: string };

export function bangSnapshot(slim: string, etag: string, generatedAt: string): BangSnapshot {
  const rows = slim.replace(LONE_SURROGATE, "\uFFFD").split("\n");
  return {
    etag,
    generatedAt,
    ascii: rows.filter((row) => ASCII_ROW.test(row)).join("\n"),
    unicode: rows.filter((row) => !ASCII_ROW.test(row)).join("\n"),
  };
}

export const bangSnapshotJson = (snapshot: BangSnapshot): string => `${JSON.stringify(snapshot, null, 2)}\n`;
