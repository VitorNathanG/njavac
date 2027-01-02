import trays.Tray;

public class ArgumentsAfterConditional {
    public static void main(String[] args) {
        Tray<String> texts = new Tray<String>();
        Tray<Integer> numbers = new Tray<Integer>();
        Object cup = (args.length == 0 ? texts : numbers).new Cup<Long>(); // error: NJS1001
    }
}
