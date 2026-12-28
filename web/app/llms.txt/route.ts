import { llmsTxt, textResponse } from "../llms";

export const dynamic = "force-static";

export async function GET() {
  return textResponse(await llmsTxt());
}
