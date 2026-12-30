"""The network, and the file that src/handwriting/network.rs reads it from."""

import struct

from alphabet import CLASSES
from picture import CHANNELS, HEIGHT


def network():
    from torch import nn

    def conv2(a, b, pool, height=3):
        layers = [nn.Conv2d(a, b, (height, 3), padding=(1 if height == 3 else 0, 1)), nn.BatchNorm2d(b), nn.ReLU()]
        return layers + ([nn.MaxPool2d(pool)] if pool else [])

    class Residual(nn.Module):
        def __init__(self, n, dilation):
            super().__init__()
            self.conv = nn.Conv1d(n, n, 5, padding=2 * dilation, dilation=dilation)
            self.norm, self.drop = nn.BatchNorm1d(n), nn.Dropout(0.15)

        def forward(self, x):
            return x + self.drop(self.norm(self.conv(x)).relu())

    class Net(nn.Module):
        def __init__(self):
            super().__init__()
            self.picture = nn.Sequential(
                *conv2(CHANNELS, 32, (2, 2)),
                *conv2(32, 64, (2, 1)),
                *conv2(64, 96, (2, 1)),
                *conv2(96, 192, None, height=HEIGHT // 8),
            )
            self.line = nn.Sequential(nn.Dropout(0.15), *(Residual(192, spread) for spread in (1, 2, 4, 8)))
            self.out = nn.Conv1d(192, len(CLASSES) + 1, 1)

        def forward(self, x):
            return self.out(self.line(self.picture(x).squeeze(2)))

    return Net()


def export(net, path):
    """Every convolution with its normalization folded in, weights as bytes:
    per layer outputs, inputs, height, width (u16 each), then per output a
    scale and a bias (f32), then the weights (i8)."""
    from torch import nn

    layers, conv = [], None
    for module in net.modules():
        if isinstance(module, (nn.Conv1d, nn.Conv2d)):
            weight = module.weight.detach()
            conv = [weight.reshape(*weight.shape[:2], -1, weight.shape[-1]).clone(), module.bias.detach().clone()]
            layers.append(conv)
        elif isinstance(module, (nn.BatchNorm1d, nn.BatchNorm2d)):
            scale = module.weight.detach() / (module.running_var + module.eps).sqrt()
            conv[0] *= scale[:, None, None, None]
            conv[1] = (conv[1] - module.running_mean) * scale + module.bias.detach()
    with open(path, "wb") as out:
        for weight, bias in layers:
            out.write(struct.pack("<4H", *weight.shape))
            scale = weight.abs().amax((1, 2, 3)).clamp(min=1e-8) / 127
            out.write(scale.numpy().astype("<f4").tobytes() + bias.numpy().astype("<f4").tobytes())
            out.write((weight / scale[:, None, None, None]).round().numpy().astype("i1").tobytes())
