// codync-cloud: long-lived, sleepable personal machines on interchangeable providers.
// The library decides and describes; the caller sends the requests and keeps the state.

import { boat } from "./boat";
import { boxd } from "./boxd";
import { e2b } from "./e2b";
import { instabox } from "./instabox";
import type { Driver, ProviderId } from "./types";

export { connectMessages } from "./connect";
export { answerBody, grpcWebAnswer, message, readMessage, text } from "./grpc-web";
export * from "./types";
export { boat, boxd, e2b, instabox };

/** Every provider's driver, by its id. */
export const drivers: Record<ProviderId, Driver> = { boat, instabox, e2b, boxd };
