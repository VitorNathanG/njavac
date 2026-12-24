public class TraceInterfaceBridge {
    static Object open(Box box) {
        return box
            .content(1);
    }

    public static void main(String[] args) {
        System.out.println(open(new Crate()));
    }
}

interface Box {
    Object content(int index);
}

interface TextBox
    extends Box {
    String content(int index);
}

abstract class Shelf implements TextBox {}

class Crate
    extends Shelf {
    public String content(int index) {
        return "" + index / (index - 1);
    }
}
