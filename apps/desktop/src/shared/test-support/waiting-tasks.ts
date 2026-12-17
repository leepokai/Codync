/** Once the tasks waiting now have run. Two timers: those tasks always run before the second, however slow the computer. */
export async function waitingTasks() {
  for (let round = 0; round < 2; round++) await new Promise((resolve) => setTimeout(resolve, 5))
}
