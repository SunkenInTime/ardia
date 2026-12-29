export class CliError extends Error {
  constructor(
    message: string,
    readonly exitCode = 1,
    readonly errorCode = "invalid_value",
  ) {
    super(message);
  }
}

export class Unsupported extends Error {
  constructor() {
    super("unsupported value shape");
  }
}

export class PythonError extends Error {
  printed: string[] = [];

  constructor(
    readonly kind: string,
    readonly text: string,
  ) {
    super(`${kind}: ${text}`);
  }
}

export class TypedError extends Error {
  constructor(
    readonly type: string,
    message: string,
  ) {
    super(message);
  }
}
