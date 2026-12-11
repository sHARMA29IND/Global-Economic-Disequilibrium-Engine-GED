# India parameter coverage

This is the coverage map for the read-only master checklist supplied for ERS.
Official dataset availability is not the same as a calibrated simulation
mechanism: the current model uses only a small, explicitly documented subset.
Dataset names below refer to the official [MoSPI eSankhyiki MCP
service](https://mcp.mospi.gov.in/).

## Checklist-to-source map

| Checklist area | Official source families | Current ERS status |
|---|---|---|
| Population, age, sex, fertility, mortality, migration, rural/urban | NFHS, Gender Statistics, NSS 78, PLFS | Household agents have a region and population weight; no age-sex cohorts, household formation, demographic transitions, or migration model. |
| Literacy, schooling, enrolment, qualifications, vocational training | UDISE+, AISHE, NSS education surveys, Gender Statistics | Not represented in the household or labor dynamics. |
| Health, disability, nutrition, healthcare access and spending | NFHS, NSS 71 health surveys, NSS 76C disability survey | Not represented. |
| Labor force, employment status, wages, worker distribution | [PLFS](https://esankhyiki.mospi.gov.in/macroindicators?product=plfs), [ASUSE](https://esankhyiki.mospi.gov.in/macroindicators?product=asuse), [ASI](https://esankhyiki.mospi.gov.in/macroindicators?product=asi) | PLFS reference values are cataloged. Household agents have only a coarse employment status; labor transitions, job quality, and labor-market matching are absent. |
| Employment type, hours, job quality, movement and unpaid work | PLFS, ASUSE, [Time Use Survey](https://esankhyiki.mospi.gov.in/macroindicators?product=tus), NSS enterprise surveys | Not represented beyond the coarse employment status and fixed company payroll cohort. |
| Household income, consumption, assets, debt and living standards | [HCES](https://esankhyiki.mospi.gov.in/macroindicators?product=hces), [NSS 77 / AIDIS](https://esankhyiki.mospi.gov.in/macroindicators?product=nss77), ASUSE | HCES MPCE benchmarks are cataloged. Agents have cash, income, expenses, savings, and total debt, but not asset composition, income sources, poverty distributions, or household transitions. |
| Business population, registration, profile and survival | ASUSE, [Economic Census](https://esankhyiki.mospi.gov.in/macroindicators?product=ec), ASI, NSS enterprise surveys | Latest public exchange filings are now ingested for NSE-listed legal entities with a selected XBRL result. There is still no representative business population, complete BSE-only financial coverage, or firm-entry/exit model. |
| Production, sales, costs, working capital and productivity | ASI, ASUSE, [National Accounts](https://esankhyiki.mospi.gov.in/macroindicators?product=nas) | Latest XBRL filings plus source-linked NSE annual/quarterly result metadata are available for current NSE symbols from 2007. Linked statement retrieval is resumable under a source-volume cap. The simulation uses only recent annual revenue growth and PBT margin to shape baselines; old partial history is excluded. 915 current NSE symbols also have an observed, dated exchange industry label used to group P&L stress results, but not mapped to SUT. Missing concepts remain missing; synthetic capacity, supplier credit, demand response, and production remain `Assumed`. |
| Suppliers, customers, logistics and competition | Industry-specific surveys and administrative datasets; no single national source provides firm-to-firm links and delivery reliability | MoSPI Supply and Use Table coefficients drive industry-level shock propagation. Recent structured public NSE order/contract disclosures provide a sparse graph of 175 exact-name listed-company links; 34 include a cross-checked INR amount, stated execution duration, and non-related-party status. A one-hop buyer shock uses caller-selected order conversion. This is not a recurring supplier register and has no delivery reliability or further cascade model. |
| Prices, inflation, industrial and services output | CPI, WPI, CPIALRL, IIP, ISP, SPPI | One actual EOD price-and-turnover snapshot (10 December 2026) is available for securities quoted that day; this is not a 2007-to-date market history. MoSPI SUT industry gross output is used in the sector run. CPI, producer-price, and broader output dynamics are not yet connected. |
| Banking, credit, financial markets and inclusion | [RBI Database on Indian Economy](https://data.rbi.org.in/DBIE/#/dbie/home), [NSS 77 / AIDIS](https://esankhyiki.mospi.gov.in/macroindicators?product=nss77) | Listed issuer debt and cash fields are preserved when reported; the synthetic company model has one simplified bank facility. RBI's Financial Inclusion Index is diagnostic only. There are no aggregate bank balance sheets, matched lender exposures, lending standards, or systemic default propagation. |
| Government revenue, spending and public finances | MoSPI National Accounts and RBI public-finance publications/DBIE | Not modeled. |
| Foreign trade, exchange rates and external finance | RBI DBIE, MoSPI National Accounts, and official trade publications | Not modeled. |
| Infrastructure, land, housing and resources | Energy Statistics, MNRE, IRRIGATION, NSS 77, RBI House Price Index | RBI House Price Index is cataloged as diagnostic only. Infrastructure, land, housing stock, water, and energy networks are not modeled. |
| Environment and shocks | ENVSTATS, Energy Statistics, IRRIGATION, and official meteorological releases | Shocks can be specified synthetically; no empirical hazard or recovery model is connected. |
| Rules, institutions and policy thresholds | Applicable central, state, and local government notifications | Not modeled as a versioned policy system. Scenario inputs can be recorded, but rules and enforcement are not implemented. |
| Consumer, firm, worker and lender behavior | Microdata and identified empirical studies are needed to estimate causal response parameters | Demand elasticity and other company inputs remain scenario assumptions. Survey sentiment is diagnostic, not a substitute for causal coefficients. |
| Derived indicators | Derived from consistently defined and sourced underlying stocks and flows | The catalog preserves source observations; it does not yet calculate national accounts, inequality, productivity, debt ratios, or labor indicators from simulated aggregates. |

## Imported reference observations

`economic_data::india_reference_catalog()` currently contains 15 official
observations: PLFS labor rates and HCES consumption benchmarks from eSankhyiki;
RBI urban/rural consumer-confidence and household inflation-expectation
surveys; and RBI financial-inclusion and house-price indices. Definitions
record units, frequency, measurement kind, and intended model role. Each
observation records period, geography, source, status, and applicable sampling
standard error or index base year.

The eSankhyiki MCP service advertises 34 datasets and 500+ indicators. This is
a source inventory, not evidence that every checklist variable is available
at the same geography, frequency, vintage, or statistical unit. In particular,
survey expectations are not realized prices; composite indices can overlap
with their component indicators; and no causal elasticity is inferred from
either. Reference observations are not automatically fed into simulation
dynamics.

The catalog structs support Serde encoding. Reconstruct persisted records with
`ParameterCatalog::from_records()` so definitions, provenance, uncertainty,
and duplicate keys are validated again when data are loaded.
