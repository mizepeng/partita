# 测试视频

单元测试用来核对预览窗口能不能放真的 MP4，都是 ffmpeg 合成的：1 秒，314×178，蓝底，四边各有 6 像素的白框，声音是 440 赫兹的正弦波。

| 文件 | 画面 | 声音 | 系统直接打开 |
| --- | --- | --- | --- |
| `h264-aac.mp4` | H.264 | AAC | 能放 |
| `h264-ipcm.mp4` | H.264 | `ipcm`，16 位，低位在前 | 放不了 |
| `h264-ipcm24.mp4` | H.264 | `ipcm`，24 位，高位在前 | 放不了 |
| `h264-fpcm.mp4` | H.264 | `fpcm`，32 位浮点，低位在前 | 放不了 |
| `hevc-aac.mp4` | HEVC，NVENC 编码 | AAC | 能放，报的大小是 320×192 |
| `hevc-ipcm.mp4` | HEVC，NVENC 编码 | `ipcm`，16 位，低位在前 | 放不了 |

生成的命令，画面和声音按上表换：

```powershell
ffmpeg -f lavfi -i "color=blue:size=314x178:rate=25:duration=1" -f lavfi -i "sine=frequency=440:duration=1:sample_rate=8000" -vf "drawbox=0:0:iw:ih:white:6" -map_metadata -1 -fflags +bitexact -c:v libx264 -preset veryslow -c:a pcm_s16le -pix_fmt yuv420p h264-ipcm.mp4
```
