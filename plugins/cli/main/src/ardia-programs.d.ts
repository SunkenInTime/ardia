declare module "ardia/programs" {
  export type ProgramFailure = {
    name: string;
    reason: string;
  };

  export type ProgramsStatus = {
    state: "none" | "linking" | "linked" | "failed";
    binDir: string | null;
    linked: string[];
    failed: ProgramFailure[];
  };

  export function status(): Promise<ProgramsStatus>;
  export function relink(): Promise<ProgramsStatus>;
}
