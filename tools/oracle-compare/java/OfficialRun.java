import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.InputStream;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.HexFormat;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;
import javax.xml.XMLConstants;
import javax.xml.parsers.DocumentBuilderFactory;
import javax.xml.parsers.SAXParserFactory;
import javax.xml.transform.Source;
import javax.xml.transform.Templates;
import javax.xml.transform.Transformer;
import javax.xml.transform.TransformerException;
import javax.xml.transform.dom.DOMResult;
import javax.xml.transform.sax.SAXSource;
import javax.xml.transform.stream.StreamSource;
import javax.xml.validation.Schema;
import javax.xml.validation.SchemaFactory;
import javax.xml.validation.Validator;
import org.w3c.dom.Document;
import org.w3c.dom.Element;
import org.w3c.dom.Node;
import org.xml.sax.ErrorHandler;
import org.xml.sax.InputSource;
import org.xml.sax.SAXParseException;

/**
 * Runs the official validation on the examples of the official package: Xerces
 * (from the JDK) for the XSDs, and Saxon-HE for the packaged XSLT.
 *
 * Development only. The ZIP is read in memory and nothing is written to disk.
 * Only counts, rule IDs, entry names and hashes are printed, as tab-separated
 * lines. With the argument "altered", it instead validates altered copies of the
 * EN 16931 examples, and prints each with what was changed, for a comparison.
 */
public final class OfficialRun {
    private static final String SCH = "http://purl.oclc.org/dsdl/schematron";
    private static final String SVRL = "http://purl.oclc.org/dsdl/svrl";
    /** Example folder, schema folder prefix, profile. XRechnung has no rules here. */
    private static final String[][] PROFILES = {
        {"Beispiele/0. MINIMUM/", "Schema/0_", "MINIMUM"},
        {"Beispiele/1. BASIC WL/", "Schema/1_", "BASIC WL"},
        {"Beispiele/2. BASIC/", "Schema/2_", "BASIC"},
        {"Beispiele/3. EN16931/", "Schema/3_", "EN 16931"},
        {"Beispiele/4. EXTENDED/", "Schema/4_", "EXTENDED"},
    };
    private static final PrintStream OUT = new PrintStream(System.out, false, StandardCharsets.UTF_8);

    private final TreeMap<String, byte[]> files = new TreeMap<>();

    public static void main(String[] args) throws Exception {
        new OfficialRun().run(Path.of(args[0]), args.length > 1 && args[1].equals("altered"));
        OUT.flush();
    }

    private void run(Path zip, boolean altered) throws Exception {
        byte[] archive = Files.readAllBytes(zip);
        line("meta", "package_sha256", sha256(archive));
        for (String jar : System.getProperty("java.class.path").split(File.pathSeparator)) {
            Path path = Path.of(jar);
            if (Files.isRegularFile(path)) {
                line("meta", path.getFileName().toString(), sha256(Files.readAllBytes(path)));
            }
        }
        System.err.println("Java " + System.getProperty("java.version") + ", " + System.getProperty("java.vendor"));
        try (ZipInputStream in = new ZipInputStream(new ByteArrayInputStream(archive))) {
            for (ZipEntry entry; (entry = in.getNextEntry()) != null; ) {
                String name = entry.getName();
                if (name.matches(".*\\.(xml|xsd|sch|xslt)")) {
                    files.put(name, in.readAllBytes());
                }
            }
        }
        if (altered) {
            altered();
            return;
        }
        for (String[] names : PROFILES) {
            Profile profile = new Profile(names[2], names[1]);
            for (Map.Entry<String, byte[]> file : files.entrySet()) {
                if (file.getKey().startsWith(names[0]) && file.getKey().endsWith(".xml")) {
                    profile.validate("example", file.getKey(), file.getValue());
                }
            }
            if (names[2].equals("EN 16931")) {
                controls(profile);
            }
        }
    }

    /** Deliberately broken copies, made in memory: an oracle must also say no. */
    private void controls(Profile profile) throws Exception {
        String name = "Beispiele/3. EN16931/E05_Einfach/E05_01_Einfach.xml";
        String xml = new String(files.get(name), StandardCharsets.UTF_8);
        profile.validate("control", "type code 999", replace(xml, "<ram:TypeCode>380<", "<ram:TypeCode>999<"));
        profile.validate("control", "amount abc",
            replace(xml, "<ram:GrandTotalAmount>", "<ram:GrandTotalAmount>abc"));
    }

    /** Each example as it is, cut off, and with two changes for each of its elements. */
    private void altered() throws Exception {
        String[] names = PROFILES[3];
        Profile profile = new Profile(names[2], names[1]);
        int number = 0;
        for (Map.Entry<String, byte[]> file : files.entrySet()) {
            if (!file.getKey().startsWith(names[0]) || !file.getKey().endsWith(".xml")) {
                continue;
            }
            String label = file.getKey().substring(file.getKey().lastIndexOf('/') + 1);
            String xml = new String(file.getValue(), StandardCharsets.UTF_8);
            line("original", HexFormat.of().formatHex(file.getValue()));
            profile.compare(label + " as it is", xml, "", "");
            profile.compare(label + " cut off", xml.substring(0, xml.length() / 2), "", "");
            for (Span span : spans(xml)) {
                String before = xml.substring(0, span.start);
                String element = xml.substring(span.start, span.end);
                String after = xml.substring(span.end);
                String place = label + " element " + span.number + " " + span.name;
                profile.compare(place + " removed", before, "", after);
                if (!span.isLeaf) {
                    profile.compare(place + " twice", before + element, element, after);
                    continue;
                }
                String value = xml.substring(span.textStart, span.textEnd);
                String[] values = {"", "0", "-1", "x", "999", value + "1", " " + value + " ", "S", "EUR", "DE", "20250230", "1.005"};
                String changed = values[number++ % values.length];
                profile.compare(place + " = '" + space(changed) + "'",
                    xml.substring(0, span.textStart), changed, xml.substring(span.textEnd));
            }
        }
    }

    private static final class Span {
        int number;
        String name;
        int start;
        int textStart;
        int textEnd;
        int end;
        boolean isLeaf = true;
    }

    /** The elements in document order. Enough for the examples, which have no CDATA. */
    private static List<Span> spans(String xml) {
        Matcher tags = Pattern.compile("<!--.*?-->|<\\?.*?\\?>|<(/?)([^\\s/>]+)[^>]*?(/?)>", Pattern.DOTALL).matcher(xml);
        List<Span> found = new ArrayList<>();
        List<Span> open = new ArrayList<>();
        while (tags.find()) {
            if (tags.group(2) == null) {
                continue;
            }
            Span span;
            if (tags.group(1).isEmpty()) {
                if (!open.isEmpty()) {
                    open.get(open.size() - 1).isLeaf = false;
                }
                span = new Span();
                span.number = found.size() + 1;
                span.name = tags.group(2);
                span.start = tags.start();
                span.textStart = tags.end();
                found.add(span);
                if (tags.group(3).isEmpty()) {
                    open.add(span);
                    continue;
                }
                span.isLeaf = false;
            } else {
                span = open.remove(open.size() - 1);
            }
            span.textEnd = tags.start();
            span.end = tags.end();
        }
        if (!open.isEmpty()) {
            throw new IllegalStateException("an example is not read correctly");
        }
        return found;
    }

    private static byte[] replace(String xml, String from, String to) {
        if (!xml.contains(from)) {
            throw new IllegalStateException("control cannot be built: " + from);
        }
        return xml.replace(from, to).getBytes(StandardCharsets.UTF_8);
    }

    private final class Profile {
        private final String name;
        private final String xsltFolder;
        private final Schema schema;
        private final Templates templates;
        /** Number of assertions and reports by rule context. */
        private final Map<String, Integer> checks = new HashMap<>();

        Profile(String name, String prefix) throws Exception {
            this.name = name;
            String sch = only(prefix, ".sch");
            String xslt = only(prefix, ".xslt");
            String folder = folder(sch);
            xsltFolder = folder(xslt);

            Document rules = dom(files.get(sch));
            int asserts = 0;
            int reports = 0;
            List<String> tests = new ArrayList<>();
            List<Element> ruleElements = elements(rules, SCH, "rule");
            for (Element rule : ruleElements) {
                int count = 0;
                for (Node child = rule.getFirstChild(); child != null; child = child.getNextSibling()) {
                    boolean isAssert = "assert".equals(child.getLocalName());
                    if (isAssert || "report".equals(child.getLocalName())) {
                        count++;
                        asserts += isAssert ? 1 : 0;
                        reports += isAssert ? 0 : 1;
                        tests.add(space(((Element) child).getAttribute("test")));
                    }
                }
                if (checks.put(rule.getAttribute("context"), count) != null) {
                    throw new IllegalStateException(sch + ": duplicate context, firings cannot be counted");
                }
            }
            Document transform = dom(files.get(xslt));
            List<String> compiled = new ArrayList<>();
            for (String kind : new String[] {"failed-assert", "successful-report"}) {
                for (Element element : elements(transform, SVRL, kind)) {
                    compiled.add(space(element.getAttribute("test")));
                }
            }
            tests.sort(null);
            compiled.sort(null);
            line("source", name, elements(rules, SCH, "pattern").size(), ruleElements.size(), asserts, reports,
                tests.equals(compiled) ? "xslt-tests-equal" : "xslt-tests-differ");

            SchemaFactory factory = SchemaFactory.newInstance(XMLConstants.W3C_XML_SCHEMA_NS_URI);
            factory.setResourceResolver((type, namespace, publicId, systemId, base) -> {
                byte[] content = files.get(folder + systemId);
                if (content == null) {
                    throw new IllegalStateException("schema outside the profile folder: " + systemId);
                }
                return new MemoryInput(systemId, content);
            });
            String root = null;
            for (String file : files.keySet()) {
                if (file.startsWith(folder) && file.endsWith(".xsd") && !file.contains("_urn_")) {
                    root = file;
                }
            }
            schema = factory.newSchema(new StreamSource(stream(files.get(root)), "memory:/root.xsd"));
            templates = new net.sf.saxon.TransformerFactoryImpl()
                .newTemplates(new StreamSource(stream(files.get(xslt)), "memory:/rules.xslt"));
        }

        /**
         * Prints the label, outcome, counts and findings with their places, and
         * how the XML is made: bytes from the start of the original, new bytes,
         * and bytes from its end.
         */
        void compare(String label, String before, String changed, String after) throws Exception {
            byte[] xml = (before + changed + after).getBytes(StandardCharsets.UTF_8);
            String content = before.getBytes(StandardCharsets.UTF_8).length + "\t"
                + HexFormat.of().formatHex(changed.getBytes(StandardCharsets.UTF_8)) + "\t"
                + after.getBytes(StandardCharsets.UTF_8).length;
            Result result;
            try {
                result = run(label, xml);
            } catch (SAXParseException e) {
                line(label, "not-well-formed", "-", "-", "-", "", "", content);
                return;
            } catch (TransformerException e) {
                line(label, "error", "-", "-", "-", "", "", content);
                return;
            }
            if (result.violations > 0) {
                line(label, "xsd-invalid", "-", "-", "-", "", "", content);
                return;
            }
            List<String> errors = places(result.errors);
            errors.addAll(places(result.reports));
            line(label, "xsd-valid", result.distinct, result.fired, result.instances,
                String.join("|", errors), String.join("|", places(result.warnings)), content);
        }

        private List<String> places(List<Element> findings) {
            List<String> places = new ArrayList<>();
            for (Element finding : findings) {
                places.add(finding.getAttribute("id") + " " + finding.getAttribute("location"));
            }
            return places;
        }

        void validate(String kind, String label, byte[] xml) throws Exception {
            Result result = run(label, xml);
            if (result.violations > 0) {
                // Rule results are only defined on schema-valid input.
                line(kind, name, label, sha256(xml), "xsd-violations:" + result.violations, "-", "-", "-", "-", "-", "-");
                return;
            }
            line(kind, name, label, sha256(xml), "xsd-valid", result.distinct, result.fired, result.instances,
                ids(result.errors), ids(result.warnings), result.reports.size());
        }

        private Result run(String label, byte[] xml) throws Exception {
            List<String> violations = new ArrayList<>();
            Validator validator = schema.newValidator();
            validator.setErrorHandler(new ErrorHandler() {
                @Override public void warning(SAXParseException e) { }
                @Override public void error(SAXParseException e) { violations.add(e.getMessage()); }
                @Override public void fatalError(SAXParseException e) throws SAXParseException { throw e; }
            });
            validator.validate(source(xml));
            if (!violations.isEmpty()) {
                return new Result(violations.size(), 0, 0, 0, List.of(), List.of(), List.of());
            }
            DOMResult result = new DOMResult();
            Transformer transformer = templates.newTransformer();
            transformer.setURIResolver((href, base) -> {
                byte[] content = files.get(xsltFolder + href);
                if (content == null) {
                    throw new TransformerException("document outside the profile folder: " + href);
                }
                return new StreamSource(stream(content), "memory:/" + href);
            });
            transformer.transform(source(xml), result);
            Document svrl = (Document) result.getNode();

            List<Element> fired = elements(svrl, SVRL, "fired-rule");
            Set<String> distinct = new HashSet<>();
            int instances = 0;
            for (Element rule : fired) {
                // The XSLT keeps line breaks as character references; in the
                // Schematron source the XML parser turned each into a space.
                // Not normalised further: two contexts differ only in spaces.
                String context = rule.getAttribute("context").replace("\r\n", " ");
                Integer count = checks.get(context);
                if (count == null) {
                    throw new IllegalStateException(label + ": fired rule is not in the Schematron source");
                }
                distinct.add(context);
                instances += count;
            }
            List<Element> errors = new ArrayList<>();
            List<Element> warnings = new ArrayList<>();
            for (Element failure : elements(svrl, SVRL, "failed-assert")) {
                ("warning".equals(failure.getAttribute("flag")) ? warnings : errors).add(failure);
            }
            return new Result(0, distinct.size(), fired.size(), instances, errors, warnings,
                elements(svrl, SVRL, "successful-report"));
        }
    }

    private String only(String prefix, String suffix) {
        List<String> found = files.keySet().stream()
            .filter(file -> file.startsWith(prefix) && file.endsWith(suffix)).toList();
        if (found.size() != 1) {
            throw new IllegalStateException("expected one " + suffix + " below " + prefix + ", found " + found.size());
        }
        return found.get(0);
    }

    private static String folder(String file) {
        return file.substring(0, file.lastIndexOf('/') + 1);
    }

    private static List<Element> elements(Document document, String namespace, String name) {
        List<Element> found = new ArrayList<>();
        collect(document, namespace, name, found);
        return found;
    }

    private static void collect(Node node, String namespace, String name, List<Element> found) {
        for (Node child = node.getFirstChild(); child != null; child = child.getNextSibling()) {
            if (child instanceof Element element && name.equals(element.getLocalName())
                && namespace.equals(element.getNamespaceURI())) {
                found.add(element);
            }
            collect(child, namespace, name, found);
        }
    }

    private static Document dom(byte[] xml) throws Exception {
        DocumentBuilderFactory factory = DocumentBuilderFactory.newInstance();
        factory.setNamespaceAware(true);
        factory.setFeature("http://apache.org/xml/features/disallow-doctype-decl", true);
        return factory.newDocumentBuilder().parse(stream(xml));
    }

    private static Source source(byte[] xml) throws Exception {
        SAXParserFactory factory = SAXParserFactory.newInstance();
        factory.setNamespaceAware(true);
        factory.setFeature("http://apache.org/xml/features/disallow-doctype-decl", true);
        return new SAXSource(factory.newSAXParser().getXMLReader(), new InputSource(stream(xml)));
    }

    private static InputStream stream(byte[] content) {
        return new ByteArrayInputStream(content);
    }

    private static String space(String text) {
        return text.strip().replaceAll("\\s+", " ");
    }

    private static String ids(List<Element> failures) {
        List<String> ids = failures.stream().map(failure -> failure.getAttribute("id")).toList();
        return ids.isEmpty() ? "-" : String.join(",", ids);
    }

    private record Result(int violations, int distinct, int fired, int instances,
        List<Element> errors, List<Element> warnings, List<Element> reports) { }

    private static String sha256(byte[] content) throws Exception {
        return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(content));
    }

    private static void line(Object... fields) {
        List<String> text = new ArrayList<>();
        for (Object field : fields) {
            text.add(field.toString());
        }
        OUT.print(String.join("\t", text) + "\n");
    }

    /** A schema file handed to Xerces from memory. */
    private record MemoryInput(String systemId, byte[] content) implements org.w3c.dom.ls.LSInput {
        @Override public InputStream getByteStream() { return stream(content); }
        @Override public String getSystemId() { return "memory:/" + systemId; }
        @Override public java.io.Reader getCharacterStream() { return null; }
        @Override public String getStringData() { return null; }
        @Override public String getPublicId() { return null; }
        @Override public String getBaseURI() { return null; }
        @Override public String getEncoding() { return null; }
        @Override public boolean getCertifiedText() { return false; }
        @Override public void setByteStream(InputStream value) { }
        @Override public void setSystemId(String value) { }
        @Override public void setCharacterStream(java.io.Reader value) { }
        @Override public void setStringData(String value) { }
        @Override public void setPublicId(String value) { }
        @Override public void setBaseURI(String value) { }
        @Override public void setEncoding(String value) { }
        @Override public void setCertifiedText(boolean value) { }
    }
}
