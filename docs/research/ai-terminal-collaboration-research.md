# Terminal collaboration protocol research

These source notes cover the November 2026 review. For the implemented
session-sharing and authorization rules see
[AI collaboration](../specification/ai-collaboration.md) and
[the bridge transport](../specification/ai-collaboration-transport.md).

## Agent and tool protocols

MCP exposes tools, resources and prompts to an assistant. ACP connects an
editor or another client to an agent. They serve different roles and can
be composed. See the [protocol comparison](https://agentclientprotocol.com/get-started/related-protocols)
and [ACP introduction](https://agentclientprotocol.com/get-started/introduction).

Microsoft documents support in Copilot Studio, VS Code,
and Agent Framework. VS Code documents adding servers by URL or launch command.
[Microsoft overview](https://learn.microsoft.com/en-us/dotnet/ai/get-started-mcp),
[VS Code configuration](https://code.visualstudio.com/docs/agent-customization/mcp-servers).
These sources do not establish identical support for every protocol revision,
notification, transport, or tool-result shape in every host.

ACP v1's terminal methods are `terminal/create`, `terminal/output`,
`terminal/wait_for_exit`, `terminal/kill`, and `terminal/release`.
Creation starts a command in a new terminal. This method set does not define
attaching to an existing interactive TabTty session and sending its keystrokes.
[ACP v1 terminals](https://agentclientprotocol.com/protocol/v1/terminals).

## MCP transports

MCP 2026-07-28 uses per-request capability metadata. A long-lived terminal
session needs its own identity independently of the MCP transport.
The client launches a stdio server as a subprocess and exchanges
newline-delimited JSON-RPC. Attaching to an existing GUI requires a
separate local channel. Streamable HTTP uses POST and request-scoped
responses. See the [MCP specification](https://modelcontextprotocol.io/specification/2026-07-28),
[transport overview](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports),
[Streamable HTTP](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http).

## Closed-environment operation

MCP standardizes context/tool exchange and does not dictate how an application
uses an LLM. Therefore a local MCP server does not, by itself, make its agent or
model local. [MCP scope](https://modelcontextprotocol.io/docs/2026-07-28/learn/architecture).

A closed deployment needs its agent, inference runtime, weights, bridge,
execution and required services inside the permitted boundary. Check
offline startup, provisioning, licensing, telemetry and update behavior.
Remote inference inside a closed network can be separate from the PC
running the terminal.

## Local inference sources

[Goose providers](https://goose-docs.ai/docs/getting-started/providers/#local-llms),
[Goose extensions](https://goose-docs.ai/docs/getting-started/using-extensions/).
[LM Studio MCP](https://lmstudio.ai/docs/app/mcp),
[offline operation](https://lmstudio.ai/docs/app/offline).
[Goose is Apache-2.0](https://github.com/aaif-goose/goose),
[Ollama is MIT](https://github.com/ollama/ollama), while the LM Studio application
uses [proprietary terms](https://lmstudio.ai/app-terms). Model weights have their
own license; a permissive inference runtime does not determine that license.
[Ollama API compatibility](https://docs.ollama.com/api/openai-compatibility),
[Ollama tool calling](https://docs.ollama.com/capabilities/tool-calling).

These references describe individual components. The source review did
not test those combinations or evaluate model quality.
