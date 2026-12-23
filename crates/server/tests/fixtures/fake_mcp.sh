#!/bin/sh
set -u

while IFS= read -r request; do
  case "$request" in
    *'"method":"initialize"'*)
      printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"fake-mcp","version":"1.0.0"}}}'
      ;;
    *'"method":"tools/list"'*)
      printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"echo","description":"Return test text","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}},{"name":"fail","description":"Return a tool error","inputSchema":{"type":"object"}}]}}'
      ;;
    *'"method":"tools/call"'*'"name":"fail"'*)
      printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"content":[{"type":"text","text":"plugin-e2e-error"}],"isError":true}}'
      ;;
    *'"method":"tools/call"'*)
      printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"content":[{"type":"text","text":"plugin-e2e-ok"}],"isError":false}}'
      ;;
  esac
done
