# tjbar: TJ for your waybar

<table>
  <tr>
    <td><img src="https://img.fish/96qmcm396u.png" width="250"></td>
    <td><img src="https://img.fish/stpsgyi17g.png" width="250"></td>
    <td><img src="https://img.fish/hsd2aut6ay.png" width="250"></td>
  </tr>
</table>

## Usage

Add a custom waybar module, for example:

```json
"custom/tj": {
    "exec": "tjbar -c 2/26 -l 165",
    "return-type": "json",
    "format": "{}",
    "interval": 3600,
    "tooltip": true
}
```

You can also style it with css:

```css
#custom-tj.not-started {
  color: #89b4fa;
}
#custom-tj.in-service {
  color: #a6e3a1;
}
#custom-tj.ended {
  color: #f38ba8;
}
#custom-tj.error {
  color: #f9e2af;
}
```

Print help with the `-h` flag to see all options.

## License

Licensed under GPLv3. See [LICENSE](LICENSE) for more details.
