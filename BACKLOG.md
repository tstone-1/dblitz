# Strategic recommendations

- [ ] **Export extreme numbers as numbers again** once `rust_xlsxwriter` releases the fix for
  jmcnamara/rust_xlsxwriter#253 (0.107.0 does not have it). After the update
  `the_writer_still_spells_out_long_numbers` fails: remove that test and `fits_excel_number`,
  expect all nine values in `a_number_too_long_for_excel_is_text_and_its_neighbours_stay_numbers`
  as numbers, and open the workbook of each engine in Excel.
