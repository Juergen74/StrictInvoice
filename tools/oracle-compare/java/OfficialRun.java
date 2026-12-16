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
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Random;
import java.util.Set;
import java.util.TreeMap;
import java.util.function.Predicate;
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
 * examples, and prints each with what was changed, for a comparison.
 */
public final class OfficialRun {
    private static final String SCH = "http://purl.oclc.org/dsdl/schematron";
    private static final String XSD = "http://www.w3.org/2001/XMLSchema";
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
            for (String[] names : PROFILES) {
                new Alterations(new Profile(names[2], names[1]), names[0]).run();
            }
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

    /** A changed copy of an example, with a label that says what was changed. */
    private record Copy(String label, String xml) { }

    /**
     * Makes altered copies of the examples of a profile. The schema says which
     * elements and attributes can be added. The same change to the same path is
     * made in two examples at most, because the examples are much alike.
     */
    private final class Alterations {
        private static final int REPEATS = 2;
        private static final int VARIANTS = 6;
        private static final int RANDOM_COPIES = 6000;
        private static final String[] VALUES =
            {"", "0", "-1", "x", "999", " x ", "S", "EUR", "DE", "20250230", "1.005", "102", "VA"};
        private static final String[] CATEGORIES = {"S", "Z", "E", "AE", "K", "G", "O", "L", "M"};

        private final Profile profile;
        private final String examples;
        private final Map<String, Integer> seen = new HashMap<>();
        private final Random random = new Random(1);

        Alterations(Profile profile, String examples) {
            this.profile = profile;
            this.examples = examples;
        }

        void run() throws Exception {
            profile.printAssertions();
            List<Copy> originals = new ArrayList<>();
            for (Map.Entry<String, byte[]> file : files.entrySet()) {
                if (file.getKey().startsWith(examples) && file.getKey().endsWith(".xml")) {
                    String label = file.getKey().substring(file.getKey().lastIndexOf('/') + 1);
                    String xml = new String(file.getValue(), StandardCharsets.UTF_8);
                    print(new Copy(label, xml), List.of(new Copy(label + " as it is", xml)));
                    originals.add(new Copy(label, withoutAttachments(xml)));
                }
            }
            for (Copy original : originals) {
                List<Copy> copies = new ArrayList<>();
                copies.add(new Copy(original.label + " cut off", original.xml.substring(0, original.xml.length() / 2)));
                for (Span span : spans(original.xml, profile.model)) {
                    for (Copy copy : changes(original, span)) {
                        String kind = copy.label.substring(copy.label.indexOf(" element ") + 9);
                        kind = kind.substring(kind.indexOf(' '));
                        if (seen.merge(span.path + kind, 1, Integer::sum) <= REPEATS) {
                            copies.add(copy);
                        }
                    }
                }
                for (String category : CATEGORIES) {
                    copies.add(allCategories(original, category));
                }
                for (int i = 0; i < RANDOM_COPIES / originals.size(); i++) {
                    copies.add(several(original));
                }
                print(original, copies);
            }
        }

        private void print(Copy original, List<Copy> copies) {
            byte[] bytes = original.xml.getBytes(StandardCharsets.UTF_8);
            line("original", HexFormat.of().formatHex(bytes));
            List<String> lines = copies.parallelStream().map(copy -> profile.compare(copy, bytes)).toList();
            lines.forEach(line -> OUT.print(line + "\n"));
        }

        /** Attachments only cost time. */
        private String withoutAttachments(String xml) {
            return xml.replaceAll("(<ram:AttachmentBinaryObject[^>]*>)[^<]*", "$1AAAA");
        }

        private Copy allCategories(Copy original, String category) {
            String xml = original.xml.replaceAll("(<ram:CategoryCode>)[^<]*", "$1" + category);
            return new Copy(original.label + " all categories " + category, xml);
        }

        /** Two to six random changes, often after a change that concerns the whole invoice. */
        private Copy several(Copy original) {
            Copy copy = original;
            if (random.nextBoolean()) {
                copy = allCategories(copy, CATEGORIES[random.nextInt(CATEGORIES.length)]);
            }
            if (random.nextInt(8) == 0) {
                copy = new Copy(copy.label + " unknown currency", copy.xml.replace("EUR", "QQQ"));
            }
            if (random.nextInt(3) == 0) {
                // Many rules ask for a tax number of the seller.
                String tax = copy.xml.replaceAll("(?s)<ram:SpecifiedTaxRegistration>.*?</ram:SpecifiedTaxRegistration>", "");
                copy = new Copy(copy.label + " without tax numbers", tax);
            }
            for (int left = 2 + random.nextInt(5); left > 0; ) {
                List<Span> spans = spans(copy.xml, profile.model);
                // The root and its children would only give schema violations.
                List<Copy> changes = changes(copy, spans.get(Math.min(2 + random.nextInt(spans.size()), spans.size() - 1)));
                Copy changed = changes.get(random.nextInt(changes.size()));
                // Only a copy that fits the schema gets to the rules.
                if (profile.fitsSchema(changed.xml)) {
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
                values.addAll(profile.literals.getOrDefault(span.localName(), List.of()));
                for (String value : values) {
                    copies.add(new Copy(label + " = '" + value + "'", replace(xml, span.textStart, span.textEnd, value)));
                }
            }
            if (span.type == null) {
                return copies;
            }
            int nameEnd = span.start + 1 + span.name.length();
            String start = xml.substring(span.start, span.textStart);
            for (String attribute : span.type.attributes.keySet()) {
                Matcher present = Pattern.compile("\\s" + attribute + "=(\"[^\"]*\"|'[^']*')").matcher(start);
                if (present.find()) {
                    int from = span.start + present.start();
                    int to = span.start + present.end();
                    copies.add(new Copy(label + " without @" + attribute, replace(xml, from, to, "")));
                    Set<String> values = new LinkedHashSet<>(List.of("x", ""));
                    values.addAll(profile.literals.getOrDefault(attribute, List.of()));
                    for (String value : values) {
                        copies.add(new Copy(label + " @" + attribute + " = '" + value + "'",
                            replace(xml, from, to, " " + attribute + "=\"" + value + "\"")));
                    }
                } else {
                    copies.add(new Copy(label + " with @" + attribute, replace(xml, nameEnd, nameEnd, " " + attribute + "=\"x\"")));
                }
            }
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
                    copies.add(new Copy(label + " plus small " + child.name, replace(xml, at, at, profile.model.instance(child, false, null))));
                    copies.add(new Copy(label + " plus full " + child.name, replace(xml, at, at, profile.model.instance(child, true, null))));
                    copies.add(new Copy(label + " plus two " + child.name, replace(xml, at, at,
                        profile.model.instance(child, true, random) + profile.model.instance(child, true, random))));
                    for (int variant = 1; variant <= VARIANTS; variant++) {
                        copies.add(new Copy(label + " plus variant " + variant + " " + child.name,
                            replace(xml, at, at, profile.model.instance(child, true, random))));
                    }
                }
            }
            return copies;
        }

        private static String replace(String xml, int start, int end, String text) {
            return xml.substring(0, start) + text + xml.substring(end);
        }
    }

    /** What the schema of a profile allows. Enough for the constructs that the official schemas use. */
    private static final class Model {
        private static final int MAX_ELEMENTS = 3000;
        private final Map<String, Type> types = new HashMap<>();
        private Declaration root;
        private final StringBuilder namespaces = new StringBuilder();

        private final Map<String, List<String>> literals;

        Model(List<Document> schemas, Map<String, List<String>> literals) {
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
            List<String> known = literals.getOrDefault(name, List.of());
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

    private static final class Span {
        int number;
        String name;
        int start;
        int textStart;
        int textEnd;
        int end;
        /** The local names from the root. */
        String path;
        /** What the schema says, if it knows the element. */
        Type type;
        final List<Span> children = new ArrayList<>();

        String localName() {
            return name.substring(name.indexOf(':') + 1);
        }
    }

    /** The elements in document order. Enough for the examples, which have no CDATA. */
    private static List<Span> spans(String xml, Model model) {
        Matcher tags = Pattern.compile("<!--.*?-->|<\\?.*?\\?>|<(/?)([^\\s/>]+)[^>]*?(/?)>", Pattern.DOTALL).matcher(xml);
        List<Span> found = new ArrayList<>();
        List<Span> open = new ArrayList<>();
        while (tags.find()) {
            if (tags.group(2) == null) {
                continue;
            }
            Span span;
            if (tags.group(1).isEmpty()) {
                span = new Span();
                span.number = found.size() + 1;
                span.name = tags.group(2);
                span.path = span.localName();
                Declaration declaration = model == null ? null : model.root;
                if (!open.isEmpty()) {
                    Span parent = open.get(open.size() - 1);
                    parent.children.add(span);
                    span.path = parent.path + "/" + span.path;
                    int index = parent.type == null ? -1 : parent.type.index(span.localName());
                    declaration = index < 0 ? null : parent.type.children.get(index);
                }
                span.type = declaration == null ? null : model.type(declaration.type);
                span.start = tags.start();
                span.textStart = tags.end();
                found.add(span);
                if (tags.group(3).isEmpty()) {
                    open.add(span);
                    continue;
                }
                span.textEnd = span.textStart;
                span.end = tags.end();
                continue;
            }
            span = open.remove(open.size() - 1);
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
        /** The same assertions and reports, with their places. */
        private final Map<String, List<Assertion>> assertions = new LinkedHashMap<>();
        private final Model model;
        /** The texts that the rules compare an element or attribute with, by its name. */
        private final Map<String, List<String>> literals = new HashMap<>();

        Profile(String name, String prefix) throws Exception {
            this.name = name;
            String sch = only(prefix, ".sch");
            String xslt = only(prefix, ".xslt");
            String folder = folder(sch);
            xsltFolder = folder(xslt);

            Document rules = dom(files.get(sch));
            String source = new String(files.get(sch), StandardCharsets.UTF_8);
            Iterator<Span> places = spans(source, null).stream()
                .filter(span -> span.localName().equals("assert") || span.localName().equals("report")).iterator();
            int asserts = 0;
            int reports = 0;
            List<String> tests = new ArrayList<>();
            List<Element> ruleElements = elements(rules, SCH, "rule");
            for (Element rule : ruleElements) {
                int count = 0;
                List<Assertion> known = new ArrayList<>();
                for (Node child = rule.getFirstChild(); child != null; child = child.getNextSibling()) {
                    boolean isAssert = "assert".equals(child.getLocalName());
                    if (isAssert || "report".equals(child.getLocalName())) {
                        count++;
                        asserts += isAssert ? 1 : 0;
                        reports += isAssert ? 0 : 1;
                        String test = space(((Element) child).getAttribute("test"));
                        tests.add(test);
                        long number = 1 + source.substring(0, places.next().start).chars().filter(c -> c == '\n').count();
                        known.add(new Assertion(((Element) child).getAttribute("id"), test, number));
                    }
                }
                assertions.put(rule.getAttribute("context"), known);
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

            List<Document> schemas = new ArrayList<>();
            for (String file : files.keySet()) {
                if (file.startsWith(folder) && file.endsWith(".xsd")) {
                    schemas.add(dom(files.get(file)));
                }
            }
            model = new Model(schemas, literals);
            Matcher comparisons = Pattern.compile("([A-Za-z]+)\\)?\\s*!?=\\s*\\(?((?:(?:'[^']*'|\"[^\"]*\")[\\s,]*)+)").matcher("");
            // Rules compare these with each other. The second code is not in any list.
            for (String currency : new String[] {"currencyID", "InvoiceCurrencyCode", "TaxCurrencyCode"}) {
                literals.put(currency, new ArrayList<>(List.of("EUR", "QQQ")));
            }
            for (Element rule : ruleElements) {
                for (Element element = rule; element != null; element = next(element)) {
                    comparisons.reset(element.getAttribute(element == rule ? "context" : "test"));
                    while (comparisons.find()) {
                        Matcher texts = Pattern.compile("'([^'<&]*)'|\"([^\"<&]*)\"").matcher(comparisons.group(2));
                        while (texts.find()) {
                            String text = texts.group(1) == null ? texts.group(2) : texts.group(1);
                            List<String> known = literals.computeIfAbsent(comparisons.group(1), key -> new ArrayList<>());
                            if (!known.contains(text)) {
                                known.add(text);
                            }
                        }
                    }
                }
            }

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

        /** The first child of a rule, or the next sibling of an assertion. */
        private static Element next(Element element) {
            Node node = element.getLocalName().equals("rule") ? element.getFirstChild() : element.getNextSibling();
            while (node != null && !(node instanceof Element)) {
                node = node.getNextSibling();
            }
            return (Element) node;
        }

        /** Each assertion and report: profile, line in the rule file, ID, and why it can never fail, if that is known. */
        void printAssertions() {
            assertions.forEach((context, rule) -> rule.forEach(it ->
                line("assertion", name, it.line, it.id.isEmpty() ? "-" : it.id, reason(context, it))));
        }

        /**
         * Recognises only the simplest tests: those without a condition, and those
         * about the number of one child or the presence of one attribute, if the
         * schema guarantees it for every element with the name of the context.
         */
        private String reason(String context, Assertion assertion) {
            if (assertion.id.isEmpty()) {
                // A report, which fails if its test is true.
                return "-";
            }
            if (assertion.test.equals("true()")) {
                return "always-true";
            }
            Matcher child = Pattern.compile("count\\(\\w+:(\\w+)\\)\\s*(=|<=|>=)\\s*1").matcher(assertion.test);
            Matcher presence = Pattern.compile("\\(\\w+:(\\w+)\\)|\\w+:(\\w+)").matcher(assertion.test);
            Matcher attribute = Pattern.compile("@(\\w+)").matcher(assertion.test);
            Predicate<Type> holds;
            if (child.matches()) {
                boolean least = !child.group(2).equals("<=");
                boolean most = !child.group(2).equals(">=");
                holds = type -> holds(type, child.group(1), least, most);
            } else if (presence.matches()) {
                String found = presence.group(1) == null ? presence.group(2) : presence.group(1);
                holds = type -> holds(type, found, true, false);
            } else if (attribute.matches()) {
                holds = type -> type.attributes.getOrDefault(attribute.group(1), false);
            } else {
                return "-";
            }
            // A condition on the last step that compares the child, or an attribute of
            // the last step, already demands that there is one.
            String condition = context.substring(context.lastIndexOf(']', context.length() - 1) < context.length() - 1
                ? context.length() : Math.max(0, context.lastIndexOf('[')));
            if (child.matches() && condition.matches("\\[\\s*\\w+:" + child.group(1) + "\\s*=\\s*\"[^\"]*\"\\s*\\]")) {
                boolean most = !child.group(2).equals(">=");
                holds = type -> holds(type, child.group(1), false, most);
            }
            String steps = context.replaceAll("\\[[^\\[\\]]*\\]", "").replaceAll("\\[[^\\[\\]]*\\]", "").strip();
            String last = steps.substring(Math.max(steps.lastIndexOf(':'), steps.lastIndexOf('/')) + 1);
            List<Type> types = model.typesOf(last);
            return !types.isEmpty() && types.stream().allMatch(holds) ? "schema" : "-";
        }

        private static boolean holds(Type type, String child, boolean least, boolean most) {
            int index = type.index(child);
            if (index < 0) {
                return !least;
            }
            Declaration found = type.children.get(index);
            return (!least || found.required) && (!most || found.single);
        }

        /**
         * The label, outcome, counts and findings with their places, and how the
         * XML is made: bytes from the start of the original, new bytes, and bytes
         * from its end. The outcome of an error has its code.
         */
        String compare(Copy copy, byte[] original) {
            byte[] xml = copy.xml.getBytes(StandardCharsets.UTF_8);
            int most = Math.min(xml.length, original.length);
            int before = 0;
            while (before < most && xml[before] == original[before]) {
                before++;
            }
            int after = 0;
            while (after < most - before && xml[xml.length - 1 - after] == original[original.length - 1 - after]) {
                after++;
            }
            String content = before + "\t" + HexFormat.of().formatHex(xml, before, xml.length - after) + "\t" + after;
            String outcome;
            try {
                Result result = run(copy.label, xml);
                if (result.violations == 0) {
                    List<String> errors = places(result.errors);
                    errors.addAll(places(result.reports));
                    return String.join("\t", copy.label, "xsd-valid", "" + result.distinct, "" + result.fired,
                        "" + result.instances, String.join("|", errors), String.join("|", places(result.warnings)), content);
                }
                outcome = "xsd-invalid";
            } catch (SAXParseException e) {
                outcome = "not-well-formed";
            } catch (net.sf.saxon.trans.XPathException e) {
                outcome = "error " + e.showErrorCode();
            } catch (Exception e) {
                throw new IllegalStateException(copy.label, e);
            }
            return String.join("\t", copy.label, outcome, "-", "-", "-", "", "", content);
        }

        /** Line of the assertion and path of the element. */
        private List<String> places(List<Element> findings) {
            List<String> places = new ArrayList<>();
            for (Element finding : findings) {
                String context = null;
                int earlier = 0;
                String id = finding.getAttribute("id");
                String test = loose(finding.getAttribute("test"));
                for (Node node = finding.getPreviousSibling(); context == null; node = node.getPreviousSibling()) {
                    if (node instanceof Element element) {
                        if (element.getLocalName().equals("fired-rule")) {
                            context = element.getAttribute("context").replace("\r\n", " ");
                        } else if (id.equals(element.getAttribute("id")) && test.equals(loose(element.getAttribute("test")))) {
                            earlier++;
                        }
                    }
                }
                Assertion found = assertions.get(context).stream()
                    .filter(it -> it.id.equals(id) && loose(it.test).equals(test)).skip(earlier).findFirst()
                    .orElseThrow(() -> new IllegalStateException("unknown assertion " + id + ": " + test + " in " + finding.getPreviousSibling()));
                String location = finding.getAttribute("location")
                    .replaceAll("\\*:([^\\[]+)\\[namespace-uri\\(\\)='([^']*)'\\]", "Q{$2}$1");
                places.add(found.line + " " + location);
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

        boolean fitsSchema(String xml) {
            try {
                return violations(xml.getBytes(StandardCharsets.UTF_8)).isEmpty();
            } catch (Exception e) {
                return false;
            }
        }

        private List<String> violations(byte[] xml) throws Exception {
            List<String> violations = new ArrayList<>();
            Validator validator = schema.newValidator();
            validator.setErrorHandler(new ErrorHandler() {
                @Override public void warning(SAXParseException e) { }
                @Override public void error(SAXParseException e) { violations.add(e.getMessage()); }
                @Override public void fatalError(SAXParseException e) throws SAXParseException { throw e; }
            });
            validator.validate(source(xml));
            return violations;
        }

        private Result run(String label, byte[] xml) throws Exception {
            List<String> violations = violations(xml);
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

    private static List<Element> elements(Node document, String namespace, String name) {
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

    /** The XSLT reports a test after evaluating what stands in braces, such as {4}. */
    private static String loose(String test) {
        return test.replaceAll("[{},\\s]", "");
    }

    private static String ids(List<Element> failures) {
        List<String> ids = failures.stream().map(failure -> failure.getAttribute("id")).toList();
        return ids.isEmpty() ? "-" : String.join(",", ids);
    }

    private record Assertion(String id, String test, long line) { }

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
