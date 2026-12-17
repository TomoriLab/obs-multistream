# Distribution and third-party notices

English · [한국어](docs/ko/THIRD_PARTY.ko.md)

Original OBS Multistream sources are licensed under the Apache License, Version 2.0. See LICENSE. Third-party components retain their own terms.

* OBS Studio and libobs use GPL-2.0-or-later. The [OBS Project policy](https://obsproject.com/forum/threads/forum-resource-and-ip-policy.178569/) requires GPL compliance for plugins linked with OBS. For distribution of the combined plugin use the GPLv3-compatible path, retain Apache notices and supply corresponding source, build scripts and applicable license texts. See [Apache's compatibility guidance](https://www.apache.org/licenses/GPL-compatibility.html).
* The dock uses the host's dynamically linked Qt 6 Widgets, Gui, Network and Core libraries. Review the [Qt terms](https://www.qt.io/licensing/open-source-lgpl-obligations) for the selected build. The plugin staging step does not redistribute the host's Qt or OBS libraries.
* The separate native settings executable uses [Zed GPUI](https://github.com/zed-industries/gpui), Apache-2.0. Review all platform-specific runtime dependencies selected by Cargo.lock before redistribution.

A local build or staging directory is for validation. Before publishing a binary, generate notices for the actual target and features, include applicable licenses and source access, and review the release package. This document does not replace the license texts.

## Service names

CHZZK, CI.ME, Twitch and YouTube are used as descriptive service names. This project is independent and does not claim endorsement, partnership or sponsorship. It distributes no CHZZK logo, modified logo or imitation. The network glyphs refer to RTMP, RTMPS and SRT regardless of the service selected. The Apache-2.0 license on the project does not grant rights to another party's trademarks. Review the [NAVER logo usage guide](https://help.naver.com/service/30044/contents/23364?osType=COMMONOS) before using any separate CHZZK brand material.
