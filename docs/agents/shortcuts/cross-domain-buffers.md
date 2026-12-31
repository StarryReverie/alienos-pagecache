# Where are the interfaces and containers for cross-domain buffers?

Search terms: shared heap, ownership, DBox, DVec.

Start with the [domain interface](../../../src/domain-lib/interface/). Trace the caller and the implementation to establish who owns the buffer. For shared-heap containers, follow allocation and release from the definitions of [DBox](../../../src/domain-lib/shared_heap/src/dbox.rs) and [DVec](../../../src/domain-lib/shared_heap/src/dvec.rs). The relevant interface determines how the buffer passes between domains.

Source: [AlienOS design](../rules/alienos-design.md#cross-domain-isolation-and-ownership). Paths checked on 2026-12-30.
