import { beforeAll, beforeEach } from "bun:test";

const nextTurn = setImmediate;
const turn = () => new Promise<void>((resolve) => void nextTurn(resolve));

beforeAll(turn);
beforeEach(turn);
