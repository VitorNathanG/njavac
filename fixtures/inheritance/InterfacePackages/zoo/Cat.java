package zoo;

public class Cat implements Animal {
    public String name() {
        return "cat";
    }

    public Cat parent() {
        return new Cat();
    }
}
