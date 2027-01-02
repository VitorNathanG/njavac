import chests.Chest;

public class StaticMemberOfPlainClass {
    public static void main(String[] args) {
        // `Tag` is declared in `Tray`, a class without type parameters.
        Chest<String>.Tray.Tag<Integer> tag = new Chest.Tray.Tag<Integer>(4); // javac: error
        System.out.println(tag.value + 1);
        // `Label` is a member of the superclass `Plain`, which has none either.
        Chest<String>.Label<String> label = new Chest.Label<String>("label");
        System.out.println(label.text.length());
    }
}
