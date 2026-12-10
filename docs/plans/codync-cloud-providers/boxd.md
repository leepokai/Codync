---
description: Read when you work on boxd cloud computers, or on the gRPC-Web calls of their driver.
---
# boxd as the fourth BYOC provider

Built 2026-12-10. How boxd fits [Codync Cloud](../codync-cloud.md); the other providers are in [the survey](../codync-cloud-providers.md).

`cloud/machines/src/boxd.ts`, fetch only, checked against the live API (2026-12-10):

- **API**: gRPC at `https://boxd.sh:9443` (Frankfurt), which also answers gRPC-Web over HTTP/1.1. The key goes as it is
  in `Authorization: Bearer bxd_…` (43 letters and digits), one org per key, reaching every machine in it. JSON isn't
  accepted, so each request is one protobuf message (two for `Exec`) in gRPC-Web frames, and `sendWith` reads an
  `application/grpc…` answer as its messages and `grpc-status` (`grpcWebAnswer`; a refusal before any message has it
  in the headers only). `grpc-web.ts` writes and reads only the wire types these messages use; the field numbers are
  boxd's `api.proto` (`boxd.api.v1.BoxdApi`). A codec of its own, as `connect.ts` is for E2B, keeps the drivers free
  of dependencies and generated code for a dozen fields; a test pins its bytes to vectors from the generated encoder.
  Reads are POSTs too, so they carry `read: true`, which `problemAfter` treats as a GET.
- **Calls**: `CreateVm {name, config {vcpu, memory_bytes}, isolated: true, labels {codync: cloud}}` (answers with the
  machine), `GetVm`, `HibernateVm` (sleep), `WakeVm`, `DestroyVm`, `ListVms`, `Whoami` (the key check). boxd takes no
  idempotency key; a second create with the same name is refused, so a create sent twice makes one machine.
- **Sleep**: a hibernate writes memory to disk with every process; the call answers in about 0.3 s, the machine reads
  `suspended` for under a second, then `hibernated`. A wake answers in about 0.3 s with the machine `running` and its
  processes where they were. Hibernate and wake answer with an empty message, read as `starting`: only a wake's answer
  is read for its state. A machine idle for 4 hours hibernates on its own (Codync's host asks sooner), and an `Exec`
  on a hibernated machine wakes it.
- **No files at create.** The setup is one `Exec`: `bash -s` as `boxd` (passwordless sudo, home `/home/boxd`), the
  script on stdin in messages of 1 MiB (one message holds at most 4 MiB); the end of the request closes stdin. The last
  message carries the exit code (field 6). It writes the files and Codync's setup script, then hands the script to
  systemd (`systemd-run --uid boxd`, a transient unit, its output in `~/.codync-setup.log`). Run as an ordinary
  service of the machine, the setup reaches the agents' user manager it starts (`codync-host install` runs
  `systemctl --user` as that user).
- **The machine**: Ubuntu 24.04 with systemd and logind (linger on), 2 vCPU / 8 GiB (`small`, boxd's default) or
  4 vCPU / 16 GiB (`medium`), 100 GB disk. Isolated: outside the org's network, with no boxd CLI, credentials or integrations inside. The key's org
  should be one used only for Codync.
- **What the key allows**: whoever controls Codync's Cloudflare account can use it on every machine of the key's
  organization, also to run commands there.
