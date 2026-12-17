import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.HexFormat;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import java.util.stream.Stream;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;
import javax.xml.parsers.DocumentBuilderFactory;
import javax.xml.transform.stream.StreamSource;
import org.w3c.dom.Document;
import org.w3c.dom.Element;
import org.w3c.dom.Node;
import org.w3c.dom.NodeList;

import de.kosit.validationtool.api.Configuration;
import de.kosit.validationtool.api.InputFactory;
import de.kosit.validationtool.api.Result;
import de.kosit.validationtool.impl.DefaultCheck;
import de.kosit.validationtool.impl.Scenario;
import de.kosit.validationtool.impl.xml.ProcessorProvider;
import net.sf.saxon.s9api.Processor;
import net.sf.saxon.s9api.QName;
import net.sf.saxon.s9api.XPathCompiler;
import net.sf.saxon.s9api.XPathSelector;
import net.sf.saxon.s9api.XdmItem;
import net.sf.saxon.s9api.XdmNode;
import net.sf.saxon.s9api.XdmValue;
import org.oclc.purl.dsdl.svrl.ActivePattern;
import org.oclc.purl.dsdl.svrl.FiredRule;
import org.oclc.purl.dsdl.svrl.SchematronOutput;

/**
 * Runs the official KoSIT validator, with the official XRechnung configuration,
 * on the official CII examples and on altered copies of one of them, and prints
 * a compact baseline.
 *
 * Development only. The validator is a comparison oracle and never part of
 * StrictInvoice. The configuration is unpacked into a temporary folder, because
 * the validator loads it from files; that folder is deleted at the end. The
 * invoices, also the altered ones, are read and made in memory only.
 *
 * Arguments: validator JAR, configuration ZIP, XRechnung test suite ZIP, CEN CII
 * ZIP, ZUGFeRD ZIP, and optionally a local folder where the complete reports are
 * written for inspection. Output, tab-separated:
 *
 *   meta      name, SHA-256
 *   scenario  position, name, Schematron steps, overrides as code=level
 *   invoice   label, SHA-256, guideline IDs, positions of all scenarios whose
 *             match is true, selected scenario, steps with their valid flag,
 *             processing errors, errors/warnings/information after the
 *             overrides, each step's errors/warnings/information before the
 *             overrides as the report's overview table shows them ("-" if
 *             the report has no such table), assessment
 *             of the report, accept recommendation of the API
 *   finding   label, step, code, level of the message, level after the
 *             overrides as the report shows it, count
 *   fired     label, pattern ID, the rules of the pattern that fired as
 *             context hash=count (the high 32 bits of FNV-1a with 64 bits of
 *             the context with white space collapsed), "-" if none fired
 *
 * Only names, hashes, codes, levels and counts are printed, never invoice text.
 */
public final class KositRun {
    private static final String REP = "http://www.xoev.de/de/validator/varl/1";
    private static final String SCN = "http://www.xoev.de/de/validator/framework/1/scenarios";
    private static final String RSM = "urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100";
    private static final String RAM =
            "urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100";

    /** Guideline IDs of the four CII scenarios, as the configuration of 2026-08-31 names them. */
    static final String CIUS = "urn:cen.eu:en16931:2017#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0";
    static final String EXTENSION = CIUS + "#conformant#urn:xeinkauf.de:kosit:extension:xrechnung_3.0";
    static final String CVD = CIUS + "#compliant#urn:xeinkauf.de:kosit:xrechnung:cvd_0.9";
    static final String EN16931 = "urn:cen.eu:en16931:2017";

    private final PrintStream out;
    private final DefaultCheck check;
    private final Processor processor;
    private final List<Scenario> scenarios;
    /** Optional local folder for the complete reports, for inspection. Never part of the baseline. */
    private Path reports;
    private final Map<String, Map<String, String>> overrides = new LinkedHashMap<>();

    public static void main(String[] args) throws Exception {
        if (args.length != 5 && args.length != 6) {
            throw new IllegalArgumentException("arguments: validator JAR, configuration ZIP, test suite ZIP,"
                    + " CEN CII ZIP, ZUGFeRD ZIP, and optionally a folder for the complete reports");
        }
        PrintStream out = new PrintStream(System.out, false, StandardCharsets.UTF_8);
        String[] names = {"validator", "configuration", "testsuite", "cen-cii", "zugferd"};
        for (int i = 0; i < names.length; i++) {
            out.println("meta\t" + names[i] + "\t" + sha256(Files.readAllBytes(Path.of(args[i]))));
        }
        Path folder = Files.createTempDirectory("kosit-configuration");
        try {
            unpack(Path.of(args[1]), folder);
            KositRun run = new KositRun(out, folder);
            if (args.length == 6) {
                run.reports = Path.of(args[5]);
            }
            run.runAll(Path.of(args[2]), Path.of(args[3]), Path.of(args[4]));
        } finally {
            try (Stream<Path> paths = Files.walk(folder)) {
                for (Path path : paths.sorted(Comparator.reverseOrder()).toList()) {
                    Files.deleteIfExists(path);
                }
            }
            out.flush();
        }
    }

    KositRun(PrintStream out, Path folder) throws Exception {
        this.out = out;
        Path definition = folder.resolve("scenarios.xml");
        this.processor = ProcessorProvider.getProcessor();
        Configuration configuration = Configuration.load(definition.toUri(), folder.toUri()).build(processor);
        this.check = new DefaultCheck(processor, configuration);
        this.scenarios = configuration.getScenarios();
        Document document = parse(Files.readAllBytes(definition));
        NodeList list = document.getElementsByTagNameNS(SCN, "scenario");
        for (int i = 0; i < list.getLength(); i++) {
            Element scenario = (Element) list.item(i);
            String name = text(child(scenario, SCN, "name"));
            Map<String, String> levels = new TreeMap<>();
            NodeList custom = scenario.getElementsByTagNameNS(SCN, "customLevel");
            for (int j = 0; j < custom.getLength(); j++) {
                Element level = (Element) custom.item(j);
                for (String code : level.getTextContent().trim().split("\\s+")) {
                    String before = levels.put(code, level.getAttribute("level"));
                    if (before != null) {
                        throw new IllegalStateException(name + " overrides " + code + " twice");
                    }
                }
            }
            overrides.put(name, levels);
            int schematron = scenario.getElementsByTagNameNS(SCN, "validateWithSchematron").getLength();
            StringBuilder line = new StringBuilder("scenario\t" + (i + 1) + "\t" + name + "\t" + schematron + "\t");
            levels.forEach((code, level) -> line.append(code).append('=').append(level).append(' '));
            out.println(line.toString().strip());
        }
    }

    void runAll(Path testsuite, Path cen, Path zugferd) throws Exception {
        Map<String, byte[]> official = new TreeMap<>();
        // The CII instances of the test suite.
        for (Map.Entry<String, byte[]> entry : entries(testsuite).entrySet()) {
            if (entry.getKey().startsWith("instances/") && entry.getKey().endsWith("_uncefact.xml")) {
                official.put("testsuite/" + entry.getKey(), entry.getValue());
            }
        }
        // The CII examples of the CEN release that KoSIT uses.
        for (Map.Entry<String, byte[]> entry : entries(cen).entrySet()) {
            if (entry.getKey().startsWith("examples/") && entry.getKey().endsWith(".xml")) {
                official.put("cen/" + entry.getKey(), entry.getValue());
            }
        }
        // The XRechnung examples of the ZUGFeRD package.
        for (Map.Entry<String, byte[]> entry : entries(zugferd).entrySet()) {
            String name = entry.getKey();
            if (name.contains("XRECHNUNG") && name.endsWith(".xml") && !name.contains("/._")) {
                official.put("zugferd/" + name.substring(name.lastIndexOf('/') + 1), entry.getValue());
            }
        }
        for (Map.Entry<String, byte[]> entry : official.entrySet()) {
            run(entry.getKey(), entry.getValue());
        }
        byte[] cius = official.get("testsuite/instances/standard/01.01a-INVOICE_uncefact.xml");
        if (cius == null) {
            throw new IllegalStateException("the test suite has no 01.01a-INVOICE_uncefact.xml");
        }
        for (Map.Entry<String, byte[]> variant : Variants.of(cius).entrySet()) {
            run("altered/" + variant.getKey(), variant.getValue());
        }
    }

    void run(String label, byte[] invoice) throws Exception {
        Result result = check.checkInput(InputFactory.read(invoice, label));
        XdmNode report = result.getReport();
        if (reports != null) {
            Path file = reports.resolve(label.replace('/', '_') + "-report.xml");
            Files.writeString(file, report.toString() + "\n<!-- processing errors:\n"
                    + String.join("\n", result.getProcessingErrors()).replace("--", "- -") + "\n-->\n");
        }
        String scenario = "-";
        for (XdmItem name : select(report, "/rep:report/rep:scenarioMatched/s:scenario/s:name")) {
            scenario = name.getStringValue().trim().replaceAll("\\s+", " ");
        }
        Map<String, String> levels = overrides.getOrDefault(scenario, Map.of());
        Map<String, Integer> findings = new TreeMap<>();
        Map<String, Integer> counts = new TreeMap<>(Map.of("error", 0, "warning", 0, "information", 0));
        List<String> steps = new ArrayList<>();
        // The report's overview table counts each step's messages by their level
        // before the overrides.
        List<String> summary = new ArrayList<>();
        for (XdmItem item : select(report, "//rep:validationStepResult")) {
            XdmNode step = (XdmNode) item;
            String id = step.getAttributeValue(new QName("id"));
            steps.add(id + "=" + step.getAttributeValue(new QName("valid")));
            summary.add(id + ":" + summaryRow(report, id));
            for (XdmItem m : select(step, "rep:message")) {
                XdmNode message = (XdmNode) m;
                String messageId = message.getAttributeValue(new QName("id"));
                String code = message.getAttributeValue(new QName("code"));
                String level = message.getAttributeValue(new QName("level"));
                code = code == null || code.isEmpty() ? "-" : code;
                // The level after the overrides, as the report's own table shows it.
                String shown = select(report, "//h:tr[h:td[1] = '" + messageId + "']/h:td[3]")
                        .stream().map(XdmItem::getStringValue).findFirst().orElse("-").trim();
                String expected = levels.getOrDefault(code, level);
                if (!shown.equals(expected)) {
                    throw new IllegalStateException(label + ": " + code + " is shown as " + shown
                            + ", but the configuration gives " + expected);
                }
                counts.merge(shown, 1, Integer::sum);
                findings.merge(id + "\t" + code + "\t" + level + "\t" + shown, 1, Integer::sum);
            }
        }
        String assessment = select(report, "/rep:report/rep:assessment/*").stream()
                .map(item -> ((XdmNode) item).getNodeName().getLocalName()).findFirst().orElse("-");
        TreeSet<String> errors = new TreeSet<>();
        for (String error : result.getProcessingErrors()) {
            Matcher code = Pattern.compile("\\b[A-Z]{4}\\d{4}\\b").matcher(error);
            errors.add(code.find() ? code.group() : error.startsWith("Error processing schematron")
                    ? "schematron-dynamic-error" : "other");
        }
        out.println(String.join("\t", "invoice", label, sha256(invoice), guidelines(invoice), matching(invoice),
                scenario, String.join(",", steps), errors.isEmpty() ? "-" : String.join(",", errors),
                counts.get("error") + "/" + counts.get("warning") + "/" + counts.get("information"),
                select(report, "//h:table[@class = 'tbl-errors']").isEmpty() ? "-" : String.join(",", summary),
                assessment, String.valueOf(result.getAcceptRecommendation())));
        findings.forEach((key, count) -> out.println("finding\t" + label + "\t" + key + "\t" + count));
        fired(label, result);
    }

    /**
     * For each pattern that a Schematron step ran, the rules that fired, by
     * the FNV-1a hash of their context with white space collapsed, and how
     * often. Only hashes and counts, so that no rule text is recorded.
     */
    void fired(String label, Result result) {
        for (SchematronOutput output : result.getSchematronResult()) {
            Map<String, Map<String, Integer>> patterns = new LinkedHashMap<>();
            Map<String, Integer> current = null;
            for (Object item : output.getActivePatternAndFiredRuleAndFailedAssert()) {
                if (item instanceof ActivePattern pattern) {
                    current = patterns.computeIfAbsent(pattern.getId(), id -> new TreeMap<>());
                } else if (item instanceof FiredRule rule) {
                    if (current == null) {
                        throw new IllegalStateException(label + ": a fired rule before any pattern");
                    }
                    current.merge(contextHash(rule.getContext()), 1, Integer::sum);
                }
            }
            patterns.forEach((id, rules) -> {
                List<String> counts = new ArrayList<>();
                rules.forEach((hash, count) -> counts.add(hash + "=" + count));
                out.println("fired\t" + label + "\t" + id + "\t" + (counts.isEmpty() ? "-" : String.join(",", counts)));
            });
        }
    }

    /**
     * The high 32 bits of FNV-1a with 64 bits of the context with white space
     * collapsed, as 8 hex digits. Short, because the baseline holds many; the
     * comparison checks that no two contexts of the rules share one.
     */
    static String contextHash(String context) {
        String collapsed = String.join(" ", context.trim().split("[ \\t\\r\\n]+"));
        long hash = 0xcbf29ce484222325L;
        for (byte b : collapsed.getBytes(StandardCharsets.UTF_8)) {
            hash ^= b & 0xff;
            hash *= 0x100000001b3L;
        }
        return String.format("%08x", hash >>> 32);
    }

    /** Errors/warnings/information of one step in the report's overview table, or "missing". */
    String summaryRow(XdmNode report, String step) throws Exception {
        XdmValue cells = select(report, "//h:table[@class = 'tbl-errors']/h:tbody/h:tr[ends-with(normalize-space(h:td[1]), '("
                + step + ")')]/h:td[position() > 1]");
        if (cells.size() != 3) {
            return "missing";
        }
        List<String> numbers = new ArrayList<>();
        for (XdmItem cell : cells) {
            numbers.add(cell.getStringValue().trim());
        }
        return String.join("/", numbers);
    }

    /** Positions of all scenarios whose match expression is true, evaluated by the validator's own selectors. */
    String matching(byte[] invoice) {
        XdmNode document;
        try {
            document = processor.newDocumentBuilder().build(new StreamSource(new ByteArrayInputStream(invoice)));
        } catch (Exception e) {
            return "not-well-formed";
        }
        List<String> found = new ArrayList<>();
        for (int i = 0; i < scenarios.size(); i++) {
            try {
                XPathSelector selector = scenarios.get(i).getMatchSelector();
                selector.setContextItem(document);
                if (selector.effectiveBooleanValue()) {
                    found.add(String.valueOf(i + 1));
                }
            } catch (Exception e) {
                found.add((i + 1) + ":error");
            }
        }
        return found.isEmpty() ? "-" : String.join(",", found);
    }

    XdmValue select(XdmNode context, String path) throws Exception {
        XPathCompiler compiler = processor.newXPathCompiler();
        compiler.declareNamespace("rep", REP);
        compiler.declareNamespace("s", SCN);
        compiler.declareNamespace("h", "http://www.w3.org/1999/xhtml");
        return compiler.evaluate(path, context);
    }

    /** The guideline IDs in document order, with white space shown, or "-". */
    static String guidelines(byte[] invoice) {
        try {
            Document document = parse(invoice);
            NodeList ids = document.getElementsByTagNameNS(RAM, "GuidelineSpecifiedDocumentContextParameter");
            List<String> found = new ArrayList<>();
            for (int i = 0; i < ids.getLength(); i++) {
                Element id = child((Element) ids.item(i), RAM, "ID");
                if (id != null) {
                    found.add(visible(id.getTextContent()));
                }
            }
            return found.isEmpty() ? "-" : String.join(" ", found);
        } catch (Exception e) {
            return "not-well-formed";
        }
    }

    static String visible(String text) {
        if (text.isEmpty()) {
            return "(empty)";
        }
        return text.replace("\\", "\\\\").replace(" ", "\\s").replace("\t", "\\t").replace("\n", "\\n")
                .replace("\r", "\\r");
    }

    static Document parse(byte[] bytes) throws Exception {
        DocumentBuilderFactory factory = DocumentBuilderFactory.newInstance();
        factory.setNamespaceAware(true);
        factory.setFeature("http://apache.org/xml/features/disallow-doctype-decl", true);
        return factory.newDocumentBuilder().parse(new ByteArrayInputStream(bytes));
    }

    static Element child(Element parent, String ns, String local) {
        for (Node node = parent.getFirstChild(); node != null; node = node.getNextSibling()) {
            if (node instanceof Element e && ns.equals(e.getNamespaceURI()) && local.equals(e.getLocalName())) {
                return e;
            }
        }
        return null;
    }

    static String text(Element element) {
        return element == null ? "-" : element.getTextContent().trim().replaceAll("\\s+", " ");
    }

    static Map<String, byte[]> entries(Path zip) throws IOException {
        Map<String, byte[]> entries = new TreeMap<>();
        try (ZipInputStream in = new ZipInputStream(Files.newInputStream(zip))) {
            for (ZipEntry entry; (entry = in.getNextEntry()) != null; ) {
                if (!entry.isDirectory()) {
                    entries.put(entry.getName(), in.readAllBytes());
                }
            }
        }
        return entries;
    }

    static void unpack(Path zip, Path folder) throws IOException {
        for (Map.Entry<String, byte[]> entry : entries(zip).entrySet()) {
            Path target = folder.resolve(entry.getKey()).normalize();
            if (!target.startsWith(folder)) {
                throw new IOException("unsafe entry " + entry.getKey());
            }
            Files.createDirectories(target.getParent());
            Files.write(target, entry.getValue());
        }
    }

    static String sha256(byte[] bytes) throws Exception {
        return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(bytes));
    }

    /**
     * Altered copies of one accepted CIUS invoice. Each name says what was changed.
     * Each change is made on the text, so that comments and white space stay.
     */
    static final class Variants {
        static Map<String, byte[]> of(byte[] original) {
            String text = new String(original, StandardCharsets.UTF_8);
            Map<String, String> v = new LinkedHashMap<>();
            String id = "<ram:ID>" + CIUS + "</ram:ID>";
            if (!text.contains(id)) {
                throw new IllegalStateException("the base invoice has no CIUS guideline ID in the expected form");
            }
            Matcher found = Pattern.compile("<ram:GuidelineSpecifiedDocumentContextParameter>\\s*"
                    + Pattern.quote(id) + "\\s*</ram:GuidelineSpecifiedDocumentContextParameter>").matcher(text);
            if (!found.find()) {
                throw new IllegalStateException("the base invoice has no guideline parameter in the expected form");
            }
            String parameter = found.group();
            // Scenario selection.
            v.put("guideline-cius", text);
            v.put("guideline-extension", text.replace(id, "<ram:ID>" + EXTENSION + "</ram:ID>"));
            v.put("guideline-cvd", text.replace(id, "<ram:ID>" + CVD + "</ram:ID>"));
            v.put("guideline-en16931", text.replace(id, "<ram:ID>" + EN16931 + "</ram:ID>"));
            v.put("guideline-unknown", text.replace(id, "<ram:ID>urn:example:not-a-guideline</ram:ID>"));
            v.put("guideline-xrechnung-2.3", text.replace(id,
                    "<ram:ID>urn:cen.eu:en16931:2017#compliant#urn:xoev-de:kosit:standard:xrechnung_2.3</ram:ID>"));
            v.put("guideline-factur-x-basic", text.replace(id,
                    "<ram:ID>urn:cen.eu:en16931:2017#compliant#urn:factur-x.eu:1p0:basic</ram:ID>"));
            v.put("guideline-spaces-around", text.replace(id, "<ram:ID> " + CIUS + " </ram:ID>"));
            v.put("guideline-comment-inside", text.replace(id,
                    "<ram:ID>" + CIUS.substring(0, 20) + "<!-- c -->" + CIUS.substring(20) + "</ram:ID>"));
            v.put("guideline-cdata", text.replace(id, "<ram:ID><![CDATA[" + CIUS + "]]></ram:ID>"));
            v.put("guideline-character-reference", text.replace(id,
                    "<ram:ID>" + CIUS.replace("#", "&#x23;") + "</ram:ID>"));
            v.put("guideline-empty", text.replace(id, "<ram:ID></ram:ID>"));
            v.put("guideline-two-cius-then-extension", text.replace(parameter, parameter
                    + parameter.replace(CIUS + "<", EXTENSION + "<")));
            v.put("guideline-two-extension-then-cius", text.replace(parameter,
                    parameter.replace(CIUS + "<", EXTENSION + "<") + parameter));
            v.put("guideline-two-unknown-then-cius", text.replace(parameter,
                    parameter.replace(CIUS + "<", "urn:example:not-a-guideline<") + parameter));
            v.put("guideline-two-en16931-then-cius", text.replace(parameter,
                    parameter.replace(CIUS + "<", EN16931 + "<") + parameter));
            // Findings and their levels.
            v.put("warning-test-indicator", text.replace("<rsm:ExchangedDocumentContext>",
                    "<rsm:ExchangedDocumentContext><ram:TestIndicator><udt:Indicator>true</udt:Indicator>"
                    + "</ram:TestIndicator>"));
            v.put("error-currency-code", text.replace("<ram:InvoiceCurrencyCode>EUR</ram:InvoiceCurrencyCode>",
                    "<ram:InvoiceCurrencyCode>ZZZ</ram:InvoiceCurrencyCode>"));
            v.put("extension-error-currency-code", v.get("error-currency-code").replace(id,
                    "<ram:ID>" + EXTENSION + "</ram:ID>"));
            // Not CII, or not XML.
            v.put("root-other-namespace", text.replace(RSM, "urn:example:other"));
            v.put("not-well-formed", text.replace("</rsm:CrossIndustryInvoice>", ""));
            // XSD errors that leave the guideline ID as it is.
            v.put("xsd-unknown-element", text.replace("<ram:TypeCode>", "<ram:Unknown/><ram:TypeCode>"));
            v.put("xsd-unknown-attribute", text.replace("<ram:TypeCode>", "<ram:TypeCode unknown=\"1\">"));
            v.put("xsd-amount-with-comma", replaceAmount(text));
            Map<String, byte[]> bytes = new LinkedHashMap<>();
            for (Map.Entry<String, String> entry : v.entrySet()) {
                if (!entry.getKey().equals("guideline-cius") && entry.getValue().equals(text)) {
                    throw new IllegalStateException("variant " + entry.getKey() + " changed nothing");
                }
                bytes.put(entry.getKey(), entry.getValue().getBytes(StandardCharsets.UTF_8));
            }
            return bytes;
        }

        /** The first amount with a decimal point gets a comma instead. */
        static String replaceAmount(String text) {
            Matcher m = Pattern.compile("(<ram:LineTotalAmount>)(-?\\d+)\\.(\\d+)(</ram:LineTotalAmount>)").matcher(text);
            if (!m.find()) {
                throw new IllegalStateException("no line total amount with a decimal point");
            }
            return text.substring(0, m.start()) + m.group(1) + m.group(2) + "," + m.group(3) + m.group(4)
                    + text.substring(m.end());
        }
    }
}
