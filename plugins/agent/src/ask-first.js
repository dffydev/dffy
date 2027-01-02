// An extension for a Pi that reviews a change: Pi runs commands without
// asking, and the change it reads may be a stranger's, with text in it that
// tells it what to run. With this it asks the user before any tool but those
// that only read. Pi blocks the call when this fails.

const READS = new Set(["read", "grep", "find", "ls"]);

const ONCE = "Run it";
const ALL = "Run it, and all others in this review";
const NO = "No";

export default function (pi) {
  let all = false;
  pi.on("tool_call", async (event, ctx) => {
    if (all || READS.has(event.toolName)) return undefined;
    if (!ctx.hasUI) return { block: true, reason: "There's nobody to ask whether it may run." };
    const input =
      event.toolName === "bash" ? event.input.command : `${event.toolName} ${JSON.stringify(event.input)}`;
    // What moves the cursor or turns the text around could hide a part of it.
    const shown = String(input).replace(/[^\P{C}\n\t]/gu, "?");
    const choice = await ctx.ui.select(`pi wants to run:\n\n${shown}`, [ONCE, ALL, NO]);
    all = choice === ALL;
    return all || choice === ONCE ? undefined : { block: true, reason: "The user said no." };
  });
}
