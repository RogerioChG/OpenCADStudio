---
summary: Lists the parent components that have no manufacturer or catalog number, and can save the list as CSV.
related: AESCHEMATICREPORT, AEEDITCOMPONENT, AEAUDIT
ribbon: Electrical tab › Reports panel (Missing Catalog)
---

## Usage
1. The **Missing Catalog Data** dialog opens. To keep the list, give a file in **Save as CSV (optional)**.
2. Click **Display**. The list opens as a table with the columns TAG, SYMBOL, MFG, CATALOG and DESC1.

## Notes
- It is the **Missing Catalog Data** report of [`AESCHEMATICREPORT`](AESCHEMATICREPORT-Command) without choosing it from the list. Fill in the missing data with [`AEEDITCOMPONENT`](AEEDITCOMPONENT-Command).
- Corresponds to AutoCAD Electrical's `AEMISSINGCATREPORT` (Show Missing Catalog Assignment); the components are not marked in the drawing.
