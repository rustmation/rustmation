import { createServer } from 'node:http'

const items = Array.from({ length: 25 }, (_, index) => `fixture-row-${index + 1}`)

createServer((request, response) => {
  if (request.method === 'GET' && request.url === '/error-with-body') {
    response.writeHead(404, { 'Content-Type': 'text/plain' }).end('private upstream response body')
    return
  }
  if (request.method !== 'GET' || request.url !== '/items') {
    response.writeHead(404).end()
    return
  }
  response.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify(items))
}).listen(Number(process.env.E2E_FIXTURE_PORT), '127.0.0.1')
