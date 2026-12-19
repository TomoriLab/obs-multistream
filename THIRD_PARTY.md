# Distribution and third-party notices

English · [한국어](docs/ko/THIRD_PARTY.ko.md)

Original OBS Multistream sources are licensed under the Apache License, Version 2.0. See LICENSE. Third-party components retain their own terms.

* OBS Studio and libobs use GPL-2.0-or-later. The [OBS Project policy](https://obsproject.com/forum/threads/forum-resource-and-ip-policy.178569/) requires GPL compliance for plugins linked with OBS. For distribution of the combined plugin use the GPLv3-compatible path, retain Apache notices and supply corresponding source, build scripts and applicable license texts. See [Apache's compatibility guidance](https://www.apache.org/licenses/GPL-compatibility.html).
* The dock uses the host's dynamically linked Qt 6 Widgets, Gui, Network and Core libraries. Review the [Qt terms](https://www.qt.io/licensing/open-source-lgpl-obligations) for the selected build. The plugin staging step does not redistribute the host's Qt or OBS libraries.
* The separate native settings executable uses [Zed GPUI](https://github.com/zed-industries/gpui), Apache-2.0. Review all platform-specific runtime dependencies selected by Cargo.lock before redistribution.

The [distribution generator](https://github.com/TomoriLab/obs-multistream/blob/main/scripts/packaging/distribute.py) includes the original Apache license, [GPLv3 text](https://github.com/TomoriLab/obs-multistream/blob/main/LICENSES/GPL-3.0.txt), `THIRD_PARTY_LICENSES.txt` and `SOURCE.txt`. The last file identifies the exact source revision. Each workflow artifact includes its source archive and build scripts alongside the installers. The original project source keeps its Apache-2.0 license.

The [notice generator](https://github.com/TomoriLab/obs-multistream/blob/main/scripts/packaging/notices.py) uses the locked runtime graph of the plugin and the GPUI application for the target architecture. [Supplemental texts and provenance](https://github.com/TomoriLab/obs-multistream/blob/main/LICENSES/rust/sources.toml) cover licenses missing from crate archives. The records explicitly identify standard license texts for `seahash`, `pathfinder_geometry` and selected `objc2` packages. Review these exceptions and the terms of the actual host libraries before redistribution. A development staging directory contains only the project's baseline notices.

## Service names

CHZZK, CI.ME, Twitch and YouTube are used as descriptive service names. This project is independent and does not claim endorsement, partnership or sponsorship. It distributes no CHZZK logo, modified logo or imitation. The network glyphs refer to RTMP, RTMPS and SRT regardless of the service selected. The Apache-2.0 license on the project does not grant rights to another party's trademarks. Review the [NAVER logo usage guide](https://help.naver.com/service/30044/contents/23364?osType=COMMONOS) before using any separate CHZZK brand material.
