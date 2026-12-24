import static zoo.Animal.LEGS;

import zoo.Animal;
import zoo.Cat;
import zoo.Named;

public class InterfacePackages {
    public static void main(String[] args) {
        Animal animal = new Cat();
        System.out.println(animal.name() + " " + animal.parent().name() + " " + LEGS);
        // The constant is inherited from an interface that is not public.
        System.out.println(Animal.ORIGIN + Kitten.ORIGIN);
        Kitten kitten = new Kitten();
        Named named = kitten;
        System.out.println(named.name() + " " + kitten.parent() + " " + ((Animal) named).parent());
    }
}

class Kitten extends Cat implements Named, Animal {
    public String name() {
        return "kitten of a " + super.name();
    }

    public Kitten parent() {
        return this;
    }

    public String toString() {
        return "itself";
    }
}
