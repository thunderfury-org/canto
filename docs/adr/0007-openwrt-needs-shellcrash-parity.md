# 上 OpenWrt 前必须对齐现网 ShellCrash 用法

> 部分条款已被 [ADR 0026](0026-unified-tproxy-and-openwrt-gateway-boundary.md) 更新：实机核查确认现网 ShellCrash 开启了 UDP 捕获（`redir_mod=Mix`），后续按统一 `tproxy`（含 TCP+UDP、FakeIP、`hosts`、`clash_api` 防护、IPv6 DNS 防泄漏）对齐。

生产路由器上的 ShellCrash 实际是：绕过大陆 IP；劫持局域网、本机、docker；只劫持常用端口的 TCP（redirect）；不劫持 UDP；不代理 IPv6。canto 在这些稳定之前不上这台 OpenWrt。OpenWrt 真机交付因此不是下一步。ADR 0005 的「接管即可」只适用于测试 Linux / netns，不适用于家里的路由器。
