# CohereMetal

The files under `CohereMetal` come from [cohere-metal](https://github.com/BradleyFarquharson/cohere-metal/tree/0a2e85f3abf74b46d0f82753abc59349310830d7/Sources/CohereMetal)
at revision `0a2e85f3abf74b46d0f82753abc59349310830d7`. See [the MIT license](CohereMetal/LICENSE.txt).

The upstream Swift package marks the shader sources as copy resources. Xcode
compiles them for iOS 18 anyway, which fails on Metal 4 operations and leaves
no source for runtime specialization. Store the two shader sources with a
`.txt` suffix and adjust the corresponding lookups in GPU and AlignmentHeads.
Only the modules required by the standard Engine are included. The app does
not ship the model weights. The package includes the license in its bundle.

Local changes remove environment overrides for model paths and GPU profiles.
Failures to create working buffers, command buffers and standard compute
encoders throw errors. The greedy decoder checks cancellation and the result
of each completed command buffer, draining pending commands on failure. A clip
that reaches its length limit no longer ends with a token left over from the
clip before it.

All command buffers, including initialization and beam search, go through
the engine's submission closure. The iOS client binds it to an active
foreground generation. A lock invalidates old submissions even after unlock.
Word timestamps also accept 2B's encoder width.
A failed Metal buffer allocation reports resource pressure separately from
invalid files and shader failures. The app uses the default GPU encoder.
