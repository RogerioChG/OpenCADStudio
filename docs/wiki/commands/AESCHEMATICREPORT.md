---
summary: Shows a schematic report of the drawing (bill of materials, components, wire from/to, terminals or missing catalog data) and can save it as CSV.
related: AEMISSINGCATREPORT, AEAUDIT, AEEDITCOMPONENT
ribbon: Electrical tab › Reports panel (Schematic Reports)
---

## Usage
1. The **Schematic Reports** dialog opens. Choose a **Report** in the list.
2. To keep it, give a file in **Save as CSV (optional)**.
3. Click **Display**. The report opens as a table with its row count; the CSV file, if any, is written first.

## Reports
| Report | Columns |
|---|---|
| **Bill of Materials** | ITEM, QTY, MFG, CATALOG, DESCRIPTION, TAGS. One line per manufacturer and catalog number; parents without catalog data are grouped by symbol. |
| **Component Report** | TAG, SYMBOL, TYPE (parent or child), REF (ladder reference), DESC1, MFG, CATALOG, INST, LOC, XREF. Terminals are left out. |
| **Wire From/To Report** | WIRENO, FROM, TO, WIRE LAYER. The component ends of each network, in drawing order, as consecutive pairs. |
| **Terminal Plan Report** | STRIP, TERMINAL, TAG, WIRENO, CONNECTS TO. |
| **Missing Catalog Data** | TAG, SYMBOL, MFG, CATALOG, DESC1 of the parents without a manufacturer or catalog number. |

## Notes
- The table headings are shown in the interface language; the CSV keeps the English ones.
- The From/To order is the drawing order of the pins, not a wiring sequence.
- Corresponds to AutoCAD Electrical's `AESCHEMATICREPORT` for the active drawing. Project reports, saved report formats, XLSX output and report tables placed in the drawing are not available yet.
