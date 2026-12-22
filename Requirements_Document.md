# 需求文档

## 1 说明

为了制作最好用的ai 控制串口的工具

## 2需求清单

1. 首先有一个简约的可以在本地使用的串口工具。参考：[github.com/jianxin2025/WindTerm](https://github.com/jianxin2025/WindTerm)
2. 这个串口工具支持远程ai 和本地ai 使用mcp进行访问本地的串口。ai可以做到以下内容：1 开关串口 、2 向串口发送命令、3 读取串口收到的消息 、4 可以保存log文件到指定位置、5 可以读取完整的log文件 、6 可以读取log的差异文件。所谓的差异文件，就是上次读取log文件时 到这次读log 的差异内容。目的是检查log时不必每次都传输完整的log文件。
3. 可以同事访问多个串口
4. 是不是可以在[github.com/jianxin2025/WindTerm](https://github.com/jianxin2025/WindTerm)的基础上增加mcp功能？
