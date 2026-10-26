/// <reference types="node" />
// Revokes nodes, as the CA would: adds them to its revocation list (`c2-node pki --revoke`), then
// hands the list to an operator node, which spreads it to the rest of the mesh. From then on every
// node drops whatever a revoked node sends, and the link popover shows it as Revoked.
//
//   npm run revoke -- ops-2
//
// C2_NODE_URL picks the operator node (ops-1 by default), C2_PKI the key directory (node/pki).
// Revocation is permanent for that node id:
// to bring the demo back, delete node/pki (a new CA and new keys) and the nodes' databases.
import { readFileSync } from 'node:fs'
import { spawnSync } from 'node:child_process'
import { fromBinary } from '@bufbuild/protobuf'
import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { SignedRevocationsSchema } from '../src/gen/c2/v1alpha/security_pb'
import { NodeClient } from '../src/lib/nodeClient'

const URL = process.env.C2_NODE_URL ?? 'ws://localhost:7070/api'
const PKI = process.env.C2_PKI ?? '../node/pki'

const nodes = process.argv.slice(2)
if (nodes.length === 0) {
  console.error('usage: npm run revoke -- <node-id> [<node-id> ...]')
  process.exit(2)
}

const made = spawnSync('../node/target/debug/c2-node', ['pki', '--dir', PKI, ...nodes.flatMap((n) => ['--revoke', n])], {
  stdio: 'inherit',
})
if (made.status !== 0) process.exit(made.status ?? 1)

const revocations = fromBinary(SignedRevocationsSchema, readFileSync(`${PKI}/revoked.bin`))
const client = new NodeClient(URL, { role: ClientRole.OPERATOR, name: 'revoke' })
await client.connect()
const serial = await client.request({ case: 'publishRevocations', value: { revocations } })
console.log(`revoked ${nodes.join(', ')}: list ${serial} is on ${URL} and spreading`)
client.close()
process.exit(0)
