public class StringSupertypeAppend {
    static int calls;
    static CharSequence text = "a";

    static int index() {
        calls++;
        return 0;
    }

    static String log(String value) {
        System.out.println("log " + value);
        return value;
    }

    static String kind(CharSequence value) {
        return "sequence " + value;
    }

    static String kind(String value) {
        return "string " + value;
    }

    public static void main(String[] args) {
        Object object = null;
        object += "b";
        Comparable comparable = "c";
        comparable += log("d");
        java.io.Serializable serializable = 'e' + "";
        System.out.println(serializable += "f");
        text += "g" + 1;
        System.out.println(object + " " + comparable + " " + serializable + " " + text);
        StringBuilder builder = new StringBuilder("i");
        CharSequence sequence = builder;
        sequence += builder.append("j").toString();
        System.out.println(sequence);
        System.out.println(kind(sequence += "k") + " " + kind("l"));
        Object[] objects = {null, text};
        objects[index()] += "h";
        System.out.println(objects[0] + " " + calls);
    }
}
