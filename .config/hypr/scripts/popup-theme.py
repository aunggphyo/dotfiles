#!/usr/bin/env python3
"""Read the shared desktop popup theme directly from Waybar's stylesheet."""
import argparse
import json
import os
from pathlib import Path
import re


def read_css(path, sources):
    path = path.expanduser().absolute()
    if str(path) in sources:
        return ""
    sources.append(str(path))
    text = re.sub(r"/\*.*?\*/", "", path.read_text(), flags=re.S)

    def imported(match):
        imported_path = Path(match[1]).expanduser()
        if not imported_path.is_absolute():
            imported_path = path.parent / imported_path
        return read_css(imported_path, sources)

    return re.sub(r'@import\s+(?:url\()?["\']([^"\']+)["\']\)?\s*;', imported, text)


def rgba(value, colors, stack=()):
    value = value.strip()
    if value.startswith("@"):
        name = value[1:]
        if name in stack:
            raise ValueError("Circular Waybar color reference")
        return rgba(colors[name], colors, (*stack, name))
    if value == "transparent":
        return [0, 0, 0, 0]
    if value.startswith("#"):
        digits = value[1:]
        if len(digits) in (3, 4):
            digits = "".join(c * 2 for c in digits)
        if len(digits) not in (6, 8):
            raise ValueError("Invalid Waybar hex color")
        channels = [int(digits[i:i + 2], 16) / 255 for i in range(0, len(digits), 2)]
        return channels if len(channels) == 4 else [*channels, 1]
    match = re.fullmatch(r"(rgb|rgba)\(([^)]+)\)", value)
    if match:
        values = [v.strip() for v in match[2].split(",")]
        channels = [float(v[:-1]) / 100 if v.endswith("%") else float(v) / 255
                    for v in values[:3]]
        alpha = float(values[3]) if len(values) == 4 else 1
        return [*channels, alpha]
    match = re.fullmatch(r"alpha\((.+),\s*([\d.]+)\)", value)
    if match:
        channels = rgba(match[1], colors, stack)
        channels[3] *= float(match[2])
        return channels
    raise ValueError("Unsupported Waybar color expression " + value)


def theme(path):
    sources = []
    css = read_css(path, sources)
    colors = dict(re.findall(r"@define-color\s+([\w-]+)\s+([^;]+);", css))
    css = re.sub(r"@define-color[^;]+;", "", css)
    rules = {}
    # Read the global typography and the base Waybar module shape. Stateful
    # selectors such as :hover and .hidden must not override the popup's base.
    for selector, body in re.findall(r"([^{}]+)\{([^{}]*)\}", css):
        selectors = [part.strip() for part in selector.split(",")]
        if "*" not in selectors and ".module" not in selectors:
            continue
        rules.update(re.findall(r"([\w-]+)\s*:\s*([^;]+);", body))

    def color(name):
        return rgba("@" + name, colors)

    values = {
        "surface": color("waybar_surface"),
        "text": color("waybar_text"),
        "muted": color("waybar_muted"),
        "border": color("waybar_border"),
        "hover": color("waybar_hover"),
        "hoverText": color("waybar_hover_text"),
        "accent": color("waybar_accent" if "waybar_accent" in colors else "waybar_hover_text"),
        "hoverBorder": color("waybar_hover_border"),
    }
    result = {}
    for name, channels in values.items():
        red, green, blue, alpha = [round(max(0, min(1, v)) * 255) for v in channels]
        result[name] = f"#{alpha:02x}{red:02x}{green:02x}{blue:02x}"
    result.update({
        "fontFamily": rules["font-family"].split(",")[0].strip().strip('"\''),
        "fontBold": rules.get("font-weight", "normal") in ("bold", "600", "700", "800", "900"),
        "radius": float(rules["border-radius"].removesuffix("px").strip()),
        "opacity": float(rules.get("opacity", "1")),
        "borderWidth": 1,
        "searchPaddingY": 8,
        "sectionPaddingX": 16,
        "footerPaddingY": 4,
        "iconGap": 12,
        "listPaddingY": 4,
        "listPaddingX": 8,
        "rowPaddingY": 4,
        "rowPaddingX": 8,
        "sources": sources,
    })

    def rofi_color(name):
        red, green, blue, alpha = values[name]
        alpha *= result["opacity"]
        return f"rgba({round(red * 255)}, {round(green * 255)}, {round(blue * 255)}, {alpha * 100:.3f}%)"

    family = result["fontFamily"]
    weight = " Bold" if result["fontBold"] else ""
    search_padding = f'{result["searchPaddingY"]}px {result["sectionPaddingX"]}px'
    footer_padding = f'{result["footerPaddingY"]}px {result["sectionPaddingX"]}px'
    result["rofi"] = "\n".join([
        f'* {{ text-color: {rofi_color("text")}; border-color: {rofi_color("border")}; font: {json.dumps(family + weight + " 11")}; }}',
        f'window {{ background-color: {rofi_color("surface")}; border: {result["borderWidth"]}px; border-color: {rofi_color("border")}; border-radius: {result["radius"]:g}px; }}',
        f'inputbar {{ padding: {search_padding}; }}',
        f'entry {{ font: {json.dumps(family + weight + " 14")}; text-color: {rofi_color("text")}; placeholder-color: {rofi_color("muted")}; }}',
        f'textbox-google {{ font: {json.dumps(family + weight + " 16")}; text-color: {rofi_color("muted")}; }}',
        f'textbox-escape {{ font: {json.dumps(family + weight + " 9")}; text-color: {rofi_color("muted")}; }}',
        f'message {{ padding: {footer_padding}; border-color: {rofi_color("border")}; }}',
        f'message textbox {{ text-color: {rofi_color("muted")}; }}',
    ])
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rofi", action="store_true")
    parser.add_argument("--style", type=Path)
    args = parser.parse_args()
    config = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config"))
    result = theme(args.style or config / "hypr/waybar/style.css")
    print(result["rofi"] if args.rofi else json.dumps(result))


if __name__ == "__main__":
    main()
