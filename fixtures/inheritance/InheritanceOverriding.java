public class InheritanceOverriding {
    static String call(Node node) {
        return node.value(1, 2L, 0.5) + " " + node.self().name() + " " + node.names().length;
    }

    static String call(Text text) {
        return "text: " + text.value(3, 4L, 1.5).length() + text.self().size;
    }

    static String call(Object other) {
        return "object";
    }

    public static void main(String[] args) {
        Node[] nodes = {new Node(), new Text(), new LongText(), null};
        for (int i = 0; i < 3; i++) {
            System.out.println(call(nodes[i]));
        }
        LongText text = new LongText();
        System.out.println(call(text) + " " + call((Object) text) + " " + text.first("a"));
        System.out.println(text.first(null) + " " + text.first((Object) "a") + " " + text.second('c'));
        System.out.println(((Node) text).first("a") + " " + text.finish() + Text.make().name());
        Text plain = text;
        System.out.println(plain.self() == text);
        System.out.println(nodes[3].self());
    }
}

class Node {
    Object value(int a, long b, double c) {
        return "node " + a + b + c;
    }

    Node self() {
        return this;
    }

    String name() {
        return "node";
    }

    Object[] names() {
        return new Object[1];
    }

    String first(Object value) {
        return "node object";
    }

    long second(long value) {
        return value;
    }

    final int finish() {
        return 3;
    }

    static Node make() {
        return new Node();
    }
}

class Text extends Node {
    int size = 2;

    protected String value(int a, long b, double c) {
        return "text " + c + b + a;
    }

    public Text self() {
        return this;
    }

    String name() {
        return "text after " + super.name();
    }

    String[] names() {
        return new String[] {"a", "b"};
    }

    String first(String value) {
        return "text string";
    }

    int second(int value) {
        return -value;
    }

    static Text make() {
        return new LongText();
    }
}

class LongText extends Text {
    public LongText self() {
        size++;
        return this;
    }

    String name() {
        return "long " + super.name() + super.self().size;
    }

    String first(Object value) {
        return "long " + super.first(value) + super.first("");
    }
}
