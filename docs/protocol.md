# FileVPN Protocol v1

The same binary protocol runs over the shared-directory, S3, and WebDAV transports. One proxy CONNECT request opens one TCP stream per session. A client UUID identifies the participant, a fresh session UUID identifies the connection, and stream ID 1 identifies the TCP stream within that session.

## Frame format

A frame is 35–16,419 bytes. Integers use big-endian byte order.

| Field        |    Bytes | Value                                                 |
| ------------ | -------: | ----------------------------------------------------- |
| Version      |        1 | `1`                                                   |
| Direction    |        1 | `0` toward the server, `1` toward the client          |
| Session UUID |       16 | Raw UUID bytes                                        |
| Sequence     |        8 | Starts at zero for each session and direction         |
| Stream ID    |        8 | Zero for session control, 1 for the active TCP stream |
| Message type |        1 | Values below                                          |
| Payload      | 0–16,384 | Type-specific bytes                                   |

| Type           |   Stream ID | Payload                                                           |
| -------------- | ----------: | ----------------------------------------------------------------- |
| 1 `Hello`      |           0 | Client UUID, 16 bytes                                             |
| 2 `Welcome`    |           0 | Empty                                                             |
| 3 `Ping`       |           0 | Empty                                                             |
| 4 `Pong`       |           0 | Empty                                                             |
| 5 `Data`       | 1 or higher | 1–16,384 bytes. The current relay uses stream 1                   |
| 6 `Open`       |           1 | UTF-8 IP address and port in Rust `SocketAddr` format             |
| 7 `OpenResult` |           1 | One byte, `0` for failure or `1` for success                      |
| 8 `HalfClose`  |           1 | Empty                                                             |
| 9 `OpenName`   |           1 | ASCII hostname and decimal port as `host:port`, at most 260 bytes |

## Session lifecycle

The client writes `Hello` and publishes a ready marker. The server claims the session by deleting the marker. It sends `Welcome` for an allowed client UUID, then receives `Open` for an IP destination or `OpenName` for a hostname. The server resolves `OpenName` using its own DNS and applies the destination policy to the resulting socket addresses. It sends a successful `OpenResult` after the destination TCP connection is established. An unknown UUID receives a failure instead of `Welcome`. Both peers need a build that supports `OpenName` for hostname requests.

`Data` carries socket bytes in each direction. `HalfClose` shuts down the write half of the receiving side's TCP socket. The opposite direction can continue until it also closes. An invalid frame, unexpected sequence, or transport failure ends the affected session. A subsequent connection starts with a new UUID.

## Storage and delivery

The shared-directory transport uses a session directory with a `ready` marker and sequenced frame files per direction. The writer closes a temporary file before renaming it to the next sequence-specific name. The reader opens that exact published file, validates it, and removes it. Reopening on each read and closing each write supports mounted filesystems where open handles can lag behind other clients' changes; distinct sequence names prevent SMB metadata lag from overwriting or removing a newer frame.

S3 and WebDAV use `ready-<UUID>` markers and `session-<UUID>/<direction>-<sequence>` frame keys within the transport prefix. The server discovers ready markers with S3 `ListObjectsV2` or WebDAV `PROPFIND` at depth 1. Frame publication uses `If-None-Match: *`. The unique sequence key lets the reader retry deletion without acknowledging a subsequent frame.

For both approaches, the next frame waits for the reader to remove the previous one. Removal acknowledges that the frame was read and validated. Writing its payload to the destination socket is a separate operation. After an ambiguous transfer failure, the stream ends and the application can open a fresh connection.

The relay closes a tunnel gracefully after `idle_timeout_secs` (default 300 seconds) without payload progress in either direction. An idle close is a normal stream end, not a connection failure. An individual socket write, handshake frame wait, or frame acknowledgment also has a 30-second deadline. While a stream is active, either direction may wait for its next data frame. Remote frame polling backs off from 25 to 400 ms, and idle remote session discovery polls every 250 ms. Both endpoints attempt session cleanup when finished. Interrupted or unpublished sessions can leave artifacts that need separate cleanup.
