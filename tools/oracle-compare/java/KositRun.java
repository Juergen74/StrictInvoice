import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.io.File;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashSet;
import java.util.Random;
import java.util.Set;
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
import javax.xml.XMLConstants;
import javax.xml.parsers.DocumentBuilderFactory;
import javax.xml.validation.SchemaFactory;
import javax.xml.validation.Validator;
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
 *
 * With "--altered" as the sixth argument, it instead validates many altered
 * copies of the CII invoices, for every one of the four CII scenarios, and
 * prints for each the change and the result, for a comparison that is run, not
 * recorded (oracle-compare kosit-altered). Output, tab-separated:
 *
 *   check     step, ID, flag, and how many checks of the step have them
 *   original  number, label, the invoice in hexadecimal
 *   copy      number of its original, label, bytes kept at the start, the
 *             changed bytes in hexadecimal, bytes kept at the end, positions of
 *             the scenarios whose match is true, selected scenario, processing
 *             errors, accept recommendation of the API, and the messages as
 *             "step code level shown location", separated by "|"; the
 *             location is the element's path, or for the schema step the
 *             parser's line and column
 *
 * These lines carry invoice content, so they are only passed to the comparison
 * and never stored.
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

    final PrintStream out;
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
            if (args.length == 6 && args[5].equals("--altered")) {
                run.runAltered(Path.of(args[2]), Path.of(args[3]), Path.of(args[4]), folder);
                return;
            }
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
        Map<String, byte[]> official = official(testsuite, cen, zugferd);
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

    /** The official CII invoices, by label. */
    static Map<String, byte[]> official(Path testsuite, Path cen, Path zugferd) throws Exception {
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
        return official;
    }

    void runAltered(Path testsuite, Path cen, Path zugferd, Path folder) throws Exception {
        Map<String, byte[]> official = official(testsuite, cen, zugferd);
        Path schema = folder.resolve("resources/cii/16b/xsd/CrossIndustryInvoice_100pD16B.xsd");
        List<String> rules = new ArrayList<>();
        try (Stream<Path> paths = Files.walk(folder)) {
            for (Path path : paths.filter(it -> it.toString().endsWith(".xsl")).toList()) {
                rules.add(Files.readString(path));
            }
        }
        // The checks of the two CII steps, so that the comparison can name the
        // ones that never failed.
        String[][] steps = {
            {"val-sch.1", "resources/cii/16b/xsl/EN16931-CII-validation.xsl"},
            {"val-sch.2", "resources/xrechnung/3.0.2/xsl/XRechnung-CII-validation.xsl"},
        };
        Pattern check = Pattern.compile("<svrl:(?:failed-assert|successful-report)\\b[^>]*>");
        for (String[] step : steps) {
            Map<String, Integer> ids = new TreeMap<>();
            Matcher found = check.matcher(Files.readString(folder.resolve(step[1])));
            while (found.find()) {
                Matcher id = Pattern.compile("\\sid=\"([^\"]*)\"").matcher(found.group());
                Matcher flag = Pattern.compile("\\sflag=\"([^\"]*)\"").matcher(found.group());
                String key = (id.find() ? id.group(1) : "-") + "\t" + (flag.find() ? flag.group(1) : "fatal");
                ids.merge(key, 1, Integer::sum);
            }
            ids.forEach((key, count) -> out.print("check\t" + step[0] + "\t" + key + "\t" + count + "\n"));
        }
        new Alterations(this, official, schema.toFile(), rules).run();
    }

    /** The result of one copy, as one "copy" line without the change. */
    String result(String label, byte[] invoice) throws Exception {
        Result result = check.checkInput(InputFactory.read(invoice, label));
        XdmNode report = result.getReport();
        String scenario = "-";
        for (XdmItem name : select(report, "/rep:report/rep:scenarioMatched/s:scenario/s:name")) {
            scenario = name.getStringValue().trim().replaceAll("\\s+", " ");
        }
        Map<String, String> levels = overrides.getOrDefault(scenario, Map.of());
        List<String> messages = new ArrayList<>();
        for (XdmItem item : select(report, "//rep:validationStepResult")) {
            XdmNode step = (XdmNode) item;
            String id = step.getAttributeValue(new QName("id"));
            for (XdmItem m : select(step, "rep:message")) {
                XdmNode message = (XdmNode) m;
                String code = message.getAttributeValue(new QName("code"));
                String level = message.getAttributeValue(new QName("level"));
                code = code == null || code.isEmpty() ? "-" : code;
                String location = message.getAttributeValue(new QName("xpathLocation"));
                if (location == null || location.isEmpty()) {
                    // The schema step gives the parser's line and column instead.
                    String line = message.getAttributeValue(new QName("lineNumber"));
                    String column = message.getAttributeValue(new QName("columnNumber"));
                    location = line == null ? "-" : line + ":" + column;
                }
                location = location.replaceAll("\\s+", "");
                messages.add(String.join(" ", id, code, level, levels.getOrDefault(code, level), location));
            }
        }
        messages.sort(null);
        TreeSet<String> errors = new TreeSet<>();
        for (String error : result.getProcessingErrors()) {
            Matcher code = Pattern.compile("\\b[A-Z]{4}\\d{4}\\b").matcher(error);
            errors.add(code.find() ? code.group() : error.startsWith("Error processing schematron")
                    ? "schematron-dynamic-error" : "other");
        }
        return String.join("\t", matching(invoice), scenario, errors.isEmpty() ? "-" : String.join(",", errors),
                String.valueOf(result.getAcceptRecommendation()), String.join("|", messages));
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

    /**
     * What the schema allows, as OfficialRun reads it; a copy, because each
     * oracle is a program of one file. Enough for the constructs of the D16B schema.
     */
    private static final class Model {
        private static final int MAX_ELEMENTS = 3000;
        private final Map<String, Type> types = new HashMap<>();
        private Declaration root;
        private final StringBuilder namespaces = new StringBuilder();

        private final Map<String, Set<String>> literals;

        Model(List<Document> schemas, Map<String, Set<String>> literals) {
            this.literals = literals;
            for (Document schema : schemas) {
                String target = schema.getDocumentElement().getAttribute("targetNamespace");
                namespaces.append(" xmlns:").append(prefix(target)).append("=\"").append(target).append('"');
                for (Node node = schema.getDocumentElement().getFirstChild(); node != null; node = node.getNextSibling()) {
                    if (node instanceof Element element) {
                        String name = element.getAttribute("name");
                        switch (element.getLocalName()) {
                            case "element" -> root = declaration(element, target);
                            case "complexType", "simpleType" -> types.put("{" + target + "}" + name, type(element, target));
                            default -> { }
                        }
                    }
                }
            }
        }

        /** Any prefix that the examples do not use. */
        private static String prefix(String namespace) {
            return "n" + Integer.toHexString(namespace.hashCode());
        }

        private Declaration declaration(Element element, String target) {
            Declaration declaration = new Declaration();
            declaration.name = element.getAttribute("name");
            declaration.prefix = prefix(target);
            declaration.required = !"0".equals(element.getAttribute("minOccurs"));
            declaration.single = element.getAttribute("maxOccurs").isEmpty() || "1".equals(element.getAttribute("maxOccurs"));
            declaration.type = reference(element, element.getAttribute("type"));
            for (Node node = element.getFirstChild(); node != null; node = node.getNextSibling()) {
                if (node instanceof Element inner) {
                    declaration.type = "{" + target + "}" + declaration.name + " inside";
                    types.put(declaration.type, type(inner, target));
                }
            }
            return declaration;
        }

        private static String reference(Element element, String name) {
            int colon = name.indexOf(':');
            String namespace = element.lookupNamespaceURI(colon < 0 ? null : name.substring(0, colon));
            return "{" + namespace + "}" + name.substring(colon + 1);
        }

        private Type type(Element definition, String target) {
            Type type = new Type();
            for (Element element : parts(definition, "element")) {
                type.children.add(declaration(element, target));
            }
            for (Element attribute : parts(definition, "attribute")) {
                type.attributes.put(attribute.getAttribute("name"), "required".equals(attribute.getAttribute("use")));
            }
            for (String derivation : new String[] {"extension", "restriction"}) {
                for (Element element : parts(definition, derivation)) {
                    type.base = reference(element, element.getAttribute("base"));
                }
            }
            return type;
        }

        /** The types of all elements with this name. */
        List<Type> typesOf(String name) {
            List<Type> found = new ArrayList<>();
            List<Declaration> declarations = new ArrayList<>(List.of(root));
            types.values().forEach(type -> declarations.addAll(type.children));
            for (Declaration declaration : declarations) {
                if (declaration.name.equals(name)) {
                    found.add(types.getOrDefault(declaration.type, new Type()));
                }
            }
            return found;
        }

        /** Without what belongs to the type of an inner element. */
        private static List<Element> parts(Node definition, String name) {
            List<Element> found = new ArrayList<>();
            for (Node child = definition.getFirstChild(); child != null; child = child.getNextSibling()) {
                if (child instanceof Element element) {
                    if (name.equals(element.getLocalName())) {
                        found.add(element);
                    }
                    if (!"element".equals(element.getLocalName())) {
                        found.addAll(parts(element, name));
                    }
                }
            }
            return found;
        }

        Type type(String name) {
            return types.get(name);
        }

        /**
         * With `random`, some optional parts are missing, some parts that may occur
         * more than once do so, and the values are often texts that a rule compares
         * them with.
         */
        String instance(Declaration declaration, boolean full, Random random) {
            StringBuilder text = new StringBuilder();
            write(declaration, full, random, text, new HashSet<>(), new int[] {0}, namespaces.toString());
            return text.toString();
        }

        private void write(Declaration declaration, boolean full, Random random, StringBuilder text, Set<String> open, int[] count, String more) {
            count[0]++;
            String name = declaration.prefix + ":" + declaration.name;
            text.append('<').append(name).append(more);
            Type type = type(declaration.type);
            if (type != null) {
                for (Map.Entry<String, Boolean> attribute : type.attributes.entrySet()) {
                    if (attribute.getValue() || full && (random == null || random.nextInt(4) > 0)) {
                        boolean isDate = attribute.getKey().equals("format") && (random == null || random.nextBoolean());
                        String value = known(attribute.getKey(), random, isDate ? "102" : "x");
                        text.append(' ').append(attribute.getKey()).append("=\"").append(value).append('"');
                    }
                }
            }
            text.append('>');
            if (type == null || type.children.isEmpty()) {
                text.append(known(declaration.name, random, value(declaration.type, random)));
            } else if (open.add(declaration.type)) {
                for (Declaration child : type.children) {
                    boolean wanted = full && (random == null || random.nextInt(4) > 0);
                    if (child.required || wanted && count[0] < MAX_ELEMENTS && !open.contains(child.type)) {
                        write(child, full, random, text, open, count, "");
                        while (full && random != null && !child.single && random.nextInt(3) == 0) {
                            write(child, full, random, text, open, count, "");
                        }
                    }
                }
                open.remove(declaration.type);
            }
            text.append("</").append(name).append('>');
        }

        private String known(String name, Random random, String otherwise) {
            List<String> known = new ArrayList<>(literals.getOrDefault(name, Set.of()));
            if (random == null || known.isEmpty() || random.nextInt(8) == 0) {
                return otherwise;
            }
            return known.get(random.nextInt(known.size()));
        }

        private String value(String name, Random random) {
            Type type = types.get(name);
            while (type != null) {
                name = type.base;
                if (name == null) {
                    return "";
                }
                type = types.get(name);
            }
            return switch (name.substring(name.indexOf('}') + 1)) {
                case "decimal" -> random == null ? "1" : List.of("0", "1", "-1", "1.005").get(random.nextInt(4));
                case "boolean" -> random == null || random.nextBoolean() ? "true" : "false";
                case "base64Binary" -> "AAAA";
                default -> random == null ? "x" : List.of("", "x", "a longer text").get(random.nextInt(3));
            };
        }
    }

    private static final class Declaration {
        String name;
        String prefix;
        String type;
        boolean required;
        boolean single;
    }

    private static final class Type {
        final List<Declaration> children = new ArrayList<>();
        /** Whether each attribute is required. */
        final Map<String, Boolean> attributes = new TreeMap<>();
        String base;

        int index(String name) {
            for (int i = 0; i < children.size(); i++) {
                if (children.get(i).name.equals(name)) {
                    return i;
                }
            }
            return -1;
        }
    }

    /** A changed copy, with a label that says what was changed. */
    record Copy(String label, String xml) { }

    /** An element of an invoice, found on its text. */
    static final class Span {
        String name;
        /** Local names from the root. */
        String path;
        int number;
        int start;
        int end;
        int textStart;
        int textEnd;
        final List<Span> children = new ArrayList<>();
        Span parent;
        /** What the schema says, if it knows the element. */
        Type type;

        String localName() {
            return name.substring(name.indexOf(':') + 1);
        }
    }

    /**
     * The elements in document order. Comments, processing instructions and
     * CDATA sections are skipped; the official invoices need no more.
     */
    static List<Span> spans(String xml, Model model) {
        List<Span> spans = new ArrayList<>();
        List<Span> open = new ArrayList<>();
        Matcher tag = Pattern.compile("<!--.*?-->|<\\?.*?\\?>|<!\\[CDATA\\[.*?]]>|<(/?)([\\w.:-]+)[^>]*?(/?)>",
                Pattern.DOTALL).matcher(xml);
        while (tag.find()) {
            if (tag.group(2) == null) {
                continue;
            }
            if (tag.group(1).isEmpty()) {
                Span span = new Span();
                span.name = tag.group(2);
                span.start = tag.start();
                span.textStart = tag.end();
                span.parent = open.isEmpty() ? null : open.get(open.size() - 1);
                span.path = (span.parent == null ? "" : span.parent.path + "/") + span.localName();
                Declaration declaration = model.root;
                if (span.parent != null) {
                    span.parent.children.add(span);
                    Type type = span.parent.type;
                    int index = type == null ? -1 : type.index(span.localName());
                    declaration = index < 0 ? null : type.children.get(index);
                }
                span.type = declaration == null ? null : model.type(declaration.type);
                span.number = spans.size();
                spans.add(span);
                if (tag.group(3).isEmpty()) {
                    open.add(span);
                } else {
                    span.end = tag.end();
                    span.textEnd = tag.end();
                }
            } else if (!open.isEmpty()) {
                Span span = open.remove(open.size() - 1);
                span.textEnd = tag.start();
                span.end = tag.end();
            }
        }
        return spans;
    }

    /**
     * Makes altered copies of the CII invoices and validates them. Each element
     * is removed, doubled, given other values and attributes, and elements that
     * other invoices have at the same path are added. Every copy is also made
     * for each of the four guideline IDs of the CII scenarios. The same change
     * at the same path is made in two invoices at most, because the invoices are
     * much alike. Then random copies with several changes, each of which keeps
     * the copy valid against the schema, so that the rules are reached.
     */
    static final class Alterations {
        private static final int REPEATS = 2;
        private static final int RANDOM_COPIES = Integer.getInteger("copies", 12000);
        private static final String[] VALUES =
            {"", "0", "-1", "x", "999", " x ", "S", "EUR", "DE", "20250230", "1.005", "102", "VA", "1e3"};
        private static final String[] CATEGORIES = {"S", "Z", "E", "AE", "K", "G", "O", "L", "M"};
        private static final String[] GUIDELINES = {CIUS, EXTENSION, CVD, EN16931};

        private final KositRun run;
        private final Map<String, byte[]> official;
        private final javax.xml.validation.Schema schema;
        /** Literals that the rules compare an element or attribute with, by its local name. */
        private final Map<String, Set<String>> literals = new HashMap<>();
        /** For each element path, examples of it from the invoices. */
        private final Map<String, List<String>> donors = new TreeMap<>();
        /** For each parent path, the order of its children's names as the invoices show it. */
        private final Map<String, List<String>> order = new HashMap<>();
        private final Map<String, Integer> seen = new HashMap<>();
        private final Random random = new Random(1);
        private final Model model;

        Alterations(KositRun run, Map<String, byte[]> official, File schema, List<String> rules) throws Exception {
            List<Document> schemas = new ArrayList<>();
            try (Stream<Path> paths = Files.list(schema.toPath().getParent())) {
                for (Path path : paths.filter(it -> it.toString().endsWith(".xsd")).sorted().toList()) {
                    schemas.add(parse(Files.readAllBytes(path)));
                }
            }
            this.model = new Model(schemas, literals);
            this.run = run;
            this.official = official;
            SchemaFactory factory = SchemaFactory.newInstance(XMLConstants.W3C_XML_SCHEMA_NS_URI);
            this.schema = factory.newSchema(schema);
            Pattern test = Pattern.compile("test=\"([^\"]*)\"");
            Pattern name = Pattern.compile("(?:ram|udt|qdt|rsm):(\\w+)|@(\\w+)");
            Pattern literal = Pattern.compile("(?:&apos;|')([^'&]{1,400})(?:&apos;|')");
            for (String rule : rules) {
                Matcher tests = test.matcher(rule);
                while (tests.find()) {
                    List<String> names = new ArrayList<>();
                    Matcher names2 = name.matcher(tests.group(1));
                    while (names2.find()) {
                        names.add(names2.group(1) != null ? names2.group(1) : names2.group(2));
                    }
                    Matcher literals2 = literal.matcher(tests.group(1));
                    while (literals2.find()) {
                        String[] tokens = literals2.group(1).trim().split("\\s+");
                        for (int i = 0; i < Math.min(tokens.length, 3); i++) {
                            for (String n : names) {
                                literals.computeIfAbsent(n, it -> new LinkedHashSet<>()).add(tokens[i]);
                            }
                        }
                    }
                }
            }
            for (byte[] invoice : official.values()) {
                String xml = withoutAttachments(new String(invoice, StandardCharsets.UTF_8));
                for (Span span : spans(xml, model)) {
                    List<String> examples = donors.computeIfAbsent(span.path, it -> new ArrayList<>());
                    if (examples.size() < 3) {
                        examples.add(xml.substring(span.start, span.end));
                    }
                    if (span.parent != null) {
                        List<String> names = order.computeIfAbsent(span.parent.path, it -> new ArrayList<>());
                        int at = names.indexOf(span.localName());
                        if (at < 0) {
                            // After the name of the previous sibling, if known.
                            int index = span.parent.children.indexOf(span);
                            int after = index == 0 ? -1 : names.indexOf(span.parent.children.get(index - 1).localName());
                            names.add(after + 1, span.localName());
                        }
                    }
                }
            }
        }

        void run() throws Exception {
            int number = 0;
            List<Copy> originals = new ArrayList<>();
            for (Map.Entry<String, byte[]> entry : official.entrySet()) {
                String xml = withoutAttachments(new String(entry.getValue(), StandardCharsets.UTF_8));
                originals.add(new Copy(entry.getKey(), xml));
            }
            for (Copy original : originals) {
                List<Copy> copies = new ArrayList<>();
                copies.add(new Copy(original.label + " as it is", original.xml));
                copies.add(new Copy(original.label + " cut off", original.xml.substring(0, original.xml.length() / 2)));
                for (String guideline : GUIDELINES) {
                    Copy switched = guideline(original, guideline);
                    if (switched != null) {
                        copies.add(switched);
                    }
                }
                for (Span span : spans(original.xml, model)) {
                    for (Copy copy : changes(original, span)) {
                        String kind = copy.label.substring(copy.label.indexOf(" element ") + 9);
                        kind = kind.substring(kind.indexOf(' '));
                        // An addition that the schema allows is made once; it
                        // mostly reaches a check that the element is not used.
                        boolean schema = kind.contains(" schema ");
                        if (seen.merge(span.path + kind, 1, Integer::sum) <= (schema ? 1 : REPEATS)) {
                            copies.add(copy);
                            // The same change under another scenario.
                            Copy other = schema ? null : guideline(copy, GUIDELINES[random.nextInt(GUIDELINES.length)]);
                            if (other != null) {
                                copies.add(other);
                            }
                        }
                    }
                }
                for (String category : CATEGORIES) {
                    copies.add(allCategories(original, category));
                }
                for (int i = 0; i < RANDOM_COPIES / originals.size(); i++) {
                    copies.add(several(original));
                }
                print(number++, original, copies);
            }
        }

        private void print(int number, Copy original, List<Copy> copies) {
            byte[] bytes = original.xml.getBytes(StandardCharsets.UTF_8);
            run.out.print("original\t" + number + "\t" + original.label + "\t" + HexFormat.of().formatHex(bytes) + "\n");
            List<String> lines = copies.parallelStream().map(copy -> {
                byte[] xml = copy.xml.getBytes(StandardCharsets.UTF_8);
                int most = Math.min(xml.length, bytes.length);
                int before = 0;
                while (before < most && xml[before] == bytes[before]) {
                    before++;
                }
                int after = 0;
                while (after < most - before && xml[xml.length - 1 - after] == bytes[bytes.length - 1 - after]) {
                    after++;
                }
                try {
                    return String.join("\t", "copy", "" + number, copy.label.replace('\t', ' '), "" + before,
                            HexFormat.of().formatHex(xml, before, xml.length - after), "" + after,
                            run.result(copy.label, xml));
                } catch (Exception e) {
                    throw new IllegalStateException(copy.label, e);
                }
            }).toList();
            lines.forEach(line -> run.out.print(line + "\n"));
            run.out.flush();
        }

        /** Attachments only cost time. */
        private static String withoutAttachments(String xml) {
            return xml.replaceAll("(<ram:AttachmentBinaryObject[^>]*>)[^<]*", "$1AAAA");
        }

        /** The copy with another guideline ID, or null if it has none or already that one. */
        private static Copy guideline(Copy copy, String guideline) {
            Matcher id = Pattern.compile("(<ram:GuidelineSpecifiedDocumentContextParameter>\\s*<ram:ID>)([^<]*)(</ram:ID>)")
                    .matcher(copy.xml);
            if (!id.find() || id.group(2).equals(guideline)) {
                return null;
            }
            String name = guideline.equals(CIUS) ? "cius" : guideline.equals(EXTENSION) ? "extension"
                    : guideline.equals(CVD) ? "cvd" : "en16931";
            return new Copy(copy.label + " as " + name,
                    copy.xml.substring(0, id.start(2)) + guideline + copy.xml.substring(id.end(2)));
        }

        private static Copy allCategories(Copy original, String category) {
            String xml = original.xml.replaceAll("(<ram:CategoryCode>)[^<]*", "$1" + category);
            return new Copy(original.label + " all categories " + category, xml);
        }

        private boolean fitsSchema(String xml) {
            try {
                Validator validator = schema.newValidator();
                validator.validate(new StreamSource(new ByteArrayInputStream(xml.getBytes(StandardCharsets.UTF_8))));
                return true;
            } catch (Exception e) {
                return false;
            }
        }

        /** Two to six random changes, each of which fits the schema. */
        private Copy several(Copy original) {
            Copy copy = original;
            if (random.nextBoolean()) {
                Copy switched = guideline(copy, GUIDELINES[random.nextInt(GUIDELINES.length)]);
                copy = switched == null ? copy : switched;
            }
            if (random.nextBoolean()) {
                copy = allCategories(copy, CATEGORIES[random.nextInt(CATEGORIES.length)]);
            }
            if (random.nextInt(8) == 0) {
                copy = new Copy(copy.label + " unknown currency", copy.xml.replace("EUR", "QQQ"));
            }
            if (random.nextInt(4) == 0) {
                String tax = copy.xml.replaceAll("(?s)<ram:SpecifiedTaxRegistration>.*?</ram:SpecifiedTaxRegistration>", "");
                copy = new Copy(copy.label + " without tax numbers", tax);
            }
            int tries = 0;
            for (int left = 2 + random.nextInt(5); left > 0 && tries < 200; tries++) {
                List<Span> spans = spans(copy.xml, model);
                List<Copy> changes = changes(copy, spans.get(Math.min(2 + random.nextInt(spans.size()), spans.size() - 1)));
                Copy changed = changes.get(random.nextInt(changes.size()));
                if (fitsSchema(changed.xml)) {
                    copy = changed;
                    left--;
                }
            }
            return copy;
        }

        private List<Copy> changes(Copy original, Span span) {
            String xml = original.xml;
            String label = original.label + " element " + span.number + " " + span.name;
            String element = xml.substring(span.start, span.end);
            List<Copy> copies = new ArrayList<>();
            copies.add(new Copy(label + " removed", replace(xml, span.start, span.end, "")));
            copies.add(new Copy(label + " twice", replace(xml, span.end, span.end, element)));
            if (span.children.isEmpty() && span.textEnd > span.textStart) {
                Set<String> values = new LinkedHashSet<>(List.of(VALUES));
                values.addAll(literals.getOrDefault(span.localName(), Set.of()));
                for (String value : values) {
                    copies.add(new Copy(label + " = '" + value + "'", replace(xml, span.textStart, span.textEnd, value)));
                }
            }
            String start = xml.substring(span.start, span.textStart);
            Matcher attributes = Pattern.compile("\\s([\\w]+)=(\"[^\"]*\"|'[^']*')").matcher(start);
            while (attributes.find()) {
                String attribute = attributes.group(1);
                int from = span.start + attributes.start();
                int to = span.start + attributes.end();
                copies.add(new Copy(label + " without @" + attribute, replace(xml, from, to, "")));
                Set<String> values = new LinkedHashSet<>(List.of("x", ""));
                values.addAll(literals.getOrDefault(attribute, Set.of()));
                for (String value : values) {
                    copies.add(new Copy(label + " @" + attribute + " = '" + value + "'",
                        replace(xml, from, to, " " + attribute + "=\"" + value + "\"")));
                }
            }
            // Elements that other invoices have here.
            if (!span.children.isEmpty()) {
                List<String> names = order.getOrDefault(span.path, List.of());
                Set<String> present = new java.util.HashSet<>();
                for (Span child : span.children) {
                    present.add(child.localName());
                }
                for (int i = 0; i < names.size(); i++) {
                    String name = names.get(i);
                    if (present.contains(name)) {
                        continue;
                    }
                    int at = span.textStart;
                    for (Span child : span.children) {
                        int index = names.indexOf(child.localName());
                        if (index >= 0 && index <= i) {
                            at = child.end;
                        }
                    }
                    List<String> examples = donors.getOrDefault(span.path + "/" + name, List.of());
                    for (int variant = 0; variant < examples.size(); variant++) {
                        copies.add(new Copy(label + " plus " + (variant + 1) + " " + name,
                                replace(xml, at, at, examples.get(variant))));
                    }
                }
            }
            if (span.type == null) {
                return copies;
            }
            int nameEnd = span.start + 1 + span.name.length();
            for (String attribute : span.type.attributes.keySet()) {
                if (!Pattern.compile("\\s" + attribute + "=").matcher(start).find()) {
                    copies.add(new Copy(label + " with @" + attribute,
                            replace(xml, nameEnd, nameEnd, " " + attribute + "=\"x\"")));
                }
            }
            // Children that the schema allows, also those no invoice has.
            if (span.textEnd > span.textStart) {
                for (int i = 0; i < span.type.children.size(); i++) {
                    Declaration child = span.type.children.get(i);
                    int at = span.textStart;
                    for (Span present : span.children) {
                        int index = span.type.index(present.localName());
                        if (index >= 0 && index <= i) {
                            at = present.end;
                        }
                    }
                    copies.add(new Copy(label + " schema small " + child.name,
                            replace(xml, at, at, model.instance(child, false, null))));
                    copies.add(new Copy(label + " schema full " + child.name,
                            replace(xml, at, at, model.instance(child, true, random))));
                }
            }
            return copies;
        }

        private static String replace(String xml, int start, int end, String text) {
            return xml.substring(0, start) + text + xml.substring(end);
        }
    }
}
