---
description: Read when asked how Claude Code, Codex or an agent framework runs several agents, or what a product means by swarm or group chat.
---
# What products do

Two patterns: agents that answer at once don't see each other, and somebody merges; agents that share one transcript
speak one at a time. "Swarm" names either of them, mostly with a lead or one active agent, not a crowd without one (our
reading). From official docs unless noted, read 2026-12-23. The studies: [overview](../agent-collaboration-research.md).

| Product | Several agents on one question | Who speaks |
|---|---|---|
| Claude Code [subagents](https://code.claude.com/docs/en/sub-agents), [agent teams](https://code.claude.com/docs/en/agent-teams) | At once, each in its own context. Subagents hand back a summary only | The lead starts them. Teammates may write each other. "Start with 3-5 teammates" |
| [Codex subagents](https://learn.chatgpt.com/docs/agent-configuration/subagents) | At once, "collecting their results in one response"; careful with several that write | The lead, mostly when asked to |
| [OpenAI Agents SDK](https://openai.github.io/openai-agents-python/multi_agent/) | At once when they don't depend on each other | A manager that calls them as tools and owns the answer, or a handoff to one |
| [Microsoft Agent Framework](https://learn.microsoft.com/en-us/agent-framework/workflows/orchestrations/concurrent) | *Concurrent*: each answers "independently", then the results are merged; meant for "brainstorming, ensemble reasoning, or voting" | *Group chat*: an orchestrator picks one next speaker, everyone sees everything |
| [AutoGen](https://microsoft.github.io/autogen/stable/user-guide/agentchat-user-guide/tutorial/teams.html) | One after another in a shared context | Round robin, a model that picks, or handoffs. "Start with a single agent"; a team without a [condition to stop](https://microsoft.github.io/autogen/stable/user-guide/agentchat-user-guide/tutorial/termination.html) "can go on forever" |
| [LangGraph swarm](https://reference.langchain.com/python/langgraph-swarm) | One is active at a time | Handoffs. The next message goes to whoever was active last |
| [CrewAI](https://docs.crewai.com/en/learn/sequential-process) | One after another, or a manager hands out and checks | The order of the tasks, or the manager |
| [Google ADK](https://adk.dev/agents/workflow-agents/parallel-agents/) | *ParallelAgent*: "no automatic sharing of conversation history" between the branches | Set in code |
| [Kimi K2.5 Agent Swarm](https://arxiv.org/abs/2602.02276) (its report) | A trained lead splits the work over subagents at once: 72.7 to 79.0 on wide searches | The lead |
| [Anthropic's research system](https://www.anthropic.com/research/multi-agent-research-system) (its post) | A lead and parallel subagents, about 15 times the tokens of a chat | The lead. One agent for a simple fact, 2 to 4 for a comparison |
| [ChatGPT group chats](https://openai.com/index/group-chats-in-chatgpt/) (being retired since July 2026) | One AI among people | It "decides when to respond and when to stay quiet"; a mention makes it answer |
