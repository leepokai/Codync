import { llmsFullTxt, textResponse } from "../llms";

export const dynamic = "force-static";

export async function GET() {
  return textResponse(await llmsFullTxt());
}
