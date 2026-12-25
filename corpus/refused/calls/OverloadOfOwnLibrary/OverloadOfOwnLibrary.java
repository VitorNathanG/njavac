public class OverloadOfOwnLibrary {
    public static void main(String[] args) {
        store.Scale.weigh(1);
        store.Scale.weigh("one");
        store.Scale.weigh(1.5); // error: NJS0001
    }
}
